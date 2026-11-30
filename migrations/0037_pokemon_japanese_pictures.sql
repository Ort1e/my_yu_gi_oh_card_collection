-- Japanese cards without a picture were never looked up anywhere else
-- (`image_from` '' straight away): look again, now that Limitless TCG's
-- Japanese scans are asked.
UPDATE pokemon_card SET image_from = NULL
WHERE catalogue = 'ja' AND image IS NULL AND image_fr IS NULL AND image_from = '';
