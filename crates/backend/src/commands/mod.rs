//! Maintenance commands, run with the server binary (Django's `manage.py`):
//!
//!   cargo run -p backend -- scrap-ban-list [--all] [--dry-run] [--date YYYY-MM-DD]…
//!   cargo run -p backend -- clean-cards [--dry-run]
//!   cargo run -p backend -- find-pictures [--dry-run]
//!   cargo run -p backend -- refresh-prices [--dry-run]
//!   cargo run -p backend -- clean-pictures [--dry-run]
//!   cargo run -p backend -- export-public [--out DIR]
//!   cargo run -p backend -- backup --to DIR [--keep DAYS]
//!   backend fetch-release --to DIR    (on the NAS: deploy/nas/update.sh)
//!   backend set-password <name> [--admin]    (the password on stdin)
//!   cargo run -p backend -- import-tournament-notes <file.json> [--dry-run]
//!
//! `--dry-run` does the work in a transaction that is rolled back and makes
//! no API call (names unknown locally are only reported).

pub(crate) mod backup;
pub(crate) mod export;
mod pictures;
mod prices;
mod release;

pub use pictures::spawn_daily as spawn_daily_picture_cleanup;
pub use prices::spawn_weekly as spawn_weekly_price_refresh;
pub use yugioh::commands::clean_cards::spawn_daily as spawn_daily_cleanup;
use yugioh::commands::{ban_list, clean_cards, find_pictures, tournament_notes};

use std::path::PathBuf;

use chrono::NaiveDate;

use common::AppState;

pub const USAGE: &str = "usage:
  backend                                   run the web server
  backend scrap-ban-list [--all] [--dry-run] [--date YYYY-MM-DD]…
      import Konami's Forbidden & Limited lists: the EU JSON's current one and
      those not imported yet (--all: re-import every EU list), then, as a
      fallback, the US pages of dates still missing (--date: also the US list
      of that date, which the US index may not link yet)
  backend clean-cards [--dry-run]
      normalise card names, link cards to the right card data, give
      the right rarity and language
  backend find-pictures [--dry-run]
      give the cards their printing's picture from Yugipedia (language,
      Extended Art…) when there is no doubt (new cards get theirs when
      added); --dry-run asks Yugipedia nothing
  backend refresh-prices [--dry-run]
      fetch today's market prices: every Yu-Gi-Oh! card from ygoprodeck and
      Cardmarket's price guide, the Pokémon cards owned or wished from TCGdex
      (the server does it weekly)
  backend clean-pictures [--dry-run]
      delete the cached card pictures (Yu-Gi-Oh!, Pokémon) no card uses any
      more; downloaded again if needed (the server does it daily)
  backend export-public [--out DIR] [--max-size-mb N]
      write the public copy of the collections (static pages: the cards,
      the Pokémon wishlist, the books, with market values) into DIR
      (default public-export/), to put on the web hosting; the pictures are
      made smaller until the copy weighs at most N MB (default 55, the OVH
      plan), the command fails if they can't be
  backend backup --to DIR [--keep DAYS]
      a copy of the data made while the server runs: DIR/app-DATE.db, the
      media mirrored into DIR/media, copies older than DAYS (14) deleted
  backend fetch-release --to DIR
      on the NAS: download the latest build of main into DIR when it isn't
      the one installed (the public release; deploy/nas/update.sh)
  backend set-password <name> [--admin]
      set a user's password, read from stdin (the user is created when
      missing; --admin makes them an admin): the way back in when locked out
  backend import-tournament-notes <file.json> [--dry-run]
      one-off: load the tournaments' old notes, transcribed into a JSON file,
      as rounds and games (tournaments that have rounds are skipped)";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Serve,
    ScrapBanList {
        all: bool,
        dry_run: bool,
        /// US lists asked for by date (`--date`, repeatable).
        dates: Vec<NaiveDate>,
    },
    CleanCards {
        dry_run: bool,
    },
    FindPictures {
        dry_run: bool,
    },
    RefreshPrices {
        dry_run: bool,
    },
    CleanPictures {
        dry_run: bool,
    },
    ExportPublic {
        out: PathBuf,
        max_size_mb: u64,
    },
    Backup {
        to: PathBuf,
        keep_days: i64,
    },
    FetchRelease {
        to: PathBuf,
    },
    ImportTournamentNotes {
        file: PathBuf,
        dry_run: bool,
    },
    SetPassword {
        name: String,
        admin: bool,
    },
}

impl Command {
    /// Parse the arguments after the program name.
    pub fn parse(args: &[String]) -> Result<Command, String> {
        let Some((name, flags)) = args.split_first() else {
            return Ok(Command::Serve);
        };
        let mut flags: Vec<&str> = flags.iter().map(String::as_str).collect();
        let dates = if name == "scrap-ban-list" {
            take_dates(&mut flags)?
        } else {
            Vec::new()
        };
        let (out, max_size) = if name == "export-public" {
            (
                take_value(&mut flags, "--out")?,
                take_value(&mut flags, "--max-size-mb")?,
            )
        } else {
            (None, None)
        };
        let (to, keep) = if name == "fetch-release" {
            (
                take_value(&mut flags, "--to")?.ok_or("fetch-release needs --to DIR")?,
                None,
            )
        } else if name == "backup" {
            (
                take_value(&mut flags, "--to")?.ok_or("backup needs --to DIR")?,
                take_value(&mut flags, "--keep")?,
            )
        } else {
            (String::new(), None)
        };
        let file = if name == "import-tournament-notes" {
            let i = flags
                .iter()
                .position(|f| !f.starts_with("--"))
                .ok_or("import-tournament-notes needs the JSON file")?;
            Some(PathBuf::from(flags.remove(i)))
        } else {
            None
        };
        let user = if name == "set-password" {
            let i = flags
                .iter()
                .position(|f| !f.starts_with("--"))
                .ok_or("set-password needs the user name")?;
            Some(flags.remove(i).to_string())
        } else {
            None
        };
        let allowed: &[&str] = match name.as_str() {
            "set-password" => &["--admin"],
            "serve" | "export-public" | "backup" | "fetch-release" => &[],
            "scrap-ban-list" => &["--all", "--dry-run"],
            "clean-cards"
            | "find-pictures"
            | "refresh-prices"
            | "clean-pictures"
            | "import-tournament-notes" => &["--dry-run"],
            other => return Err(format!("unknown command {other:?}")),
        };
        if let Some(bad) = flags.iter().find(|f| !allowed.contains(f)) {
            return Err(format!("unknown option {bad:?} for {name}"));
        }
        let has = |flag: &str| flags.contains(&flag);
        Ok(match name.as_str() {
            "scrap-ban-list" => Command::ScrapBanList {
                all: has("--all"),
                dry_run: has("--dry-run"),
                dates,
            },
            "clean-cards" => Command::CleanCards {
                dry_run: has("--dry-run"),
            },
            "find-pictures" => Command::FindPictures {
                dry_run: has("--dry-run"),
            },
            "refresh-prices" => Command::RefreshPrices {
                dry_run: has("--dry-run"),
            },
            "clean-pictures" => Command::CleanPictures {
                dry_run: has("--dry-run"),
            },
            "export-public" => Command::ExportPublic {
                out: out.map_or_else(|| PathBuf::from("public-export"), PathBuf::from),
                max_size_mb: match max_size {
                    Some(mb) => mb
                        .parse()
                        .map_err(|_| format!("--max-size-mb needs a number of MB, got {mb:?}"))?,
                    None => export::DEFAULT_MAX_SIZE_MB,
                },
            },
            "fetch-release" => Command::FetchRelease {
                to: PathBuf::from(to),
            },
            "backup" => Command::Backup {
                to: PathBuf::from(to),
                keep_days: match keep {
                    Some(days) => days
                        .parse()
                        .ok()
                        .filter(|d| *d > 0)
                        .ok_or(format!("--keep takes a number of days, not {days:?}"))?,
                    None => 14,
                },
            },
            "import-tournament-notes" => Command::ImportTournamentNotes {
                file: file.unwrap_or_default(),
                dry_run: has("--dry-run"),
            },
            "set-password" => Command::SetPassword {
                name: user.unwrap_or_default(),
                admin: has("--admin"),
            },
            _ => Command::Serve,
        })
    }
}

/// `backend set-password`: the password comes from stdin, never from an
/// argument (the shell history and `ps` would keep it).
async fn set_password(state: &AppState, name: &str, admin: bool) -> anyhow::Result<()> {
    let name = name.to_lowercase();
    if !common::web::auth::valid_user_name(&name) {
        anyhow::bail!("a user name is lower case letters, digits and _");
    }
    let input = std::io::read_to_string(std::io::stdin())?;
    let password = input.trim_end_matches(['\r', '\n']);
    if password.is_empty() {
        anyhow::bail!("no password on stdin");
    }
    let created = common::web::users::set_password(&state.pool, &name, password, admin)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    println!(
        "{} {name}{}",
        if created {
            "created"
        } else {
            "password changed for"
        },
        if admin { " (admin)" } else { "" }
    );
    Ok(())
}

/// Remove `flag VALUE` from `flags`: the value, `None` without the flag.
fn take_value(flags: &mut Vec<&str>, flag: &str) -> Result<Option<String>, String> {
    let Some(i) = flags.iter().position(|f| *f == flag) else {
        return Ok(None);
    };
    let value = flags
        .get(i + 1)
        .filter(|v| !v.starts_with("--"))
        .ok_or(format!("{flag} needs a value"))?
        .to_string();
    flags.drain(i..=i + 1);
    Ok(Some(value))
}

/// Remove the `--date YYYY-MM-DD` pairs from `flags` and parse their dates.
fn take_dates(flags: &mut Vec<&str>) -> Result<Vec<NaiveDate>, String> {
    let mut dates = Vec::new();
    while let Some(i) = flags.iter().position(|f| *f == "--date") {
        let value = flags.get(i + 1).ok_or("--date needs a date (YYYY-MM-DD)")?;
        let date = value
            .parse()
            .map_err(|_| format!("invalid date {value:?} for --date (YYYY-MM-DD)"))?;
        dates.push(date);
        flags.drain(i..=i + 1);
    }
    Ok(dates)
}

/// Run a maintenance command (anything but `Serve`).
pub async fn run(command: Command, state: &AppState) -> anyhow::Result<()> {
    match command {
        Command::Serve => unreachable!("the server is started by main"),
        Command::ScrapBanList {
            all,
            dry_run,
            dates,
        } => ban_list::scrap(state, all, dry_run, &dates).await,
        Command::CleanCards { dry_run } => clean_cards::clean(state, dry_run).await,
        Command::FindPictures { dry_run } => find_pictures::find(state, dry_run).await,
        Command::RefreshPrices { dry_run } => prices::refresh(state, dry_run).await,
        Command::CleanPictures { dry_run } => pictures::clean(state, dry_run).await,
        Command::Backup { to, keep_days } => backup::run(state, &to, keep_days).await,
        Command::FetchRelease { to } => release::run(&state.http, &to).await,
        Command::ExportPublic { out, max_size_mb } => {
            export::export(state, &out, std::path::Path::new("static"), max_size_mb).await
        }
        Command::ImportTournamentNotes { file, dry_run } => {
            tournament_notes::import(state, &file, dry_run).await
        }
        Command::SetPassword { name, admin } => set_password(state, &name, admin).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, String> {
        Command::parse(
            &args
                .iter()
                .map(std::string::ToString::to_string)
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn parses_commands() {
        assert_eq!(parse(&[]), Ok(Command::Serve));
        assert_eq!(parse(&["serve"]), Ok(Command::Serve));
        assert_eq!(
            parse(&["scrap-ban-list", "--dry-run"]),
            Ok(Command::ScrapBanList {
                all: false,
                dry_run: true,
                dates: vec![],
            })
        );
        assert_eq!(
            parse(&[
                "scrap-ban-list",
                "--date",
                "2026-10-19",
                "--all",
                "--date",
                "2026-05-18"
            ]),
            Ok(Command::ScrapBanList {
                all: true,
                dry_run: false,
                dates: vec![
                    NaiveDate::from_ymd_opt(2026, 10, 19).unwrap(),
                    NaiveDate::from_ymd_opt(2026, 5, 18).unwrap(),
                ],
            })
        );
        assert!(parse(&["scrap-ban-list", "--date"]).is_err());
        assert!(parse(&["scrap-ban-list", "--date", "19/10/2026"]).is_err());
        assert!(parse(&["clean-cards", "--date", "2026-10-19"]).is_err());
        assert_eq!(
            parse(&["clean-cards"]),
            Ok(Command::CleanCards { dry_run: false })
        );
        assert!(parse(&["clean-cards", "--all"]).is_err());
        assert_eq!(
            parse(&["refresh-prices", "--dry-run"]),
            Ok(Command::RefreshPrices { dry_run: true })
        );
        assert_eq!(
            parse(&["clean-pictures"]),
            Ok(Command::CleanPictures { dry_run: false })
        );
        assert_eq!(
            parse(&["export-public"]),
            Ok(Command::ExportPublic {
                out: PathBuf::from("public-export"),
                max_size_mb: 55
            })
        );
        assert_eq!(
            parse(&["export-public", "--out", "/tmp/site"]),
            Ok(Command::ExportPublic {
                out: PathBuf::from("/tmp/site"),
                max_size_mb: 55
            })
        );
        assert_eq!(
            parse(&["export-public", "--max-size-mb", "40"]),
            Ok(Command::ExportPublic {
                out: PathBuf::from("public-export"),
                max_size_mb: 40
            })
        );
        assert!(parse(&["export-public", "--max-size-mb", "big"]).is_err());
        assert!(parse(&["export-public", "--out"]).is_err());
        assert_eq!(
            parse(&["backup", "--to", "/Data500/b", "--keep", "7"]),
            Ok(Command::Backup {
                to: PathBuf::from("/Data500/b"),
                keep_days: 7
            })
        );
        assert_eq!(
            parse(&["backup", "--to", "b"]),
            Ok(Command::Backup {
                to: PathBuf::from("b"),
                keep_days: 14
            })
        );
        assert!(parse(&["backup"]).is_err());
        assert_eq!(
            parse(&["fetch-release", "--to", "/apps/collection/next"]),
            Ok(Command::FetchRelease {
                to: PathBuf::from("/apps/collection/next")
            })
        );
        assert!(parse(&["backup", "--to", "b", "--keep", "zero"]).is_err());
        assert_eq!(
            parse(&["import-tournament-notes", "--dry-run", "notes.json"]),
            Ok(Command::ImportTournamentNotes {
                file: PathBuf::from("notes.json"),
                dry_run: true,
            })
        );
        assert!(parse(&["import-tournament-notes"]).is_err());
        assert!(parse(&["import-tournament-notes", "a.json", "b.json"]).is_err());
        assert_eq!(
            parse(&["set-password", "--admin", "ortie"]),
            Ok(Command::SetPassword {
                name: "ortie".into(),
                admin: true,
            })
        );
        assert!(parse(&["set-password"]).is_err());
        assert!(parse(&["set-password", "ortie", "--dry-run"]).is_err());
        assert!(parse(&["nope"]).is_err());
    }
}
