use std::collections::HashMap;

use indexmap::IndexMap;

use crate::schema::{DECORATED, GENUINE, Schema, SchemaItem, UNIQUE, UNUSUAL};
use crate::sku::{Item, STRANGE};

const EXCLUSIVE_GENUINE: [(u32, u32); 11] = [
    (810, 831),     // Red-Tape Recorder
    (811, 832),     // Huo-Long Heater
    (812, 833),     // Flying Guillotine
    (813, 834),     // Neon Annihilator
    (814, 835),     // Triad Trinket
    (815, 836),     // Champ Stamp
    (816, 837),     // Marxman
    (817, 838),     // Human Cannonball
    (30720, 30740), // Arkham Cowl
    (30721, 30741), // Firefly
    (30724, 30739), // Fear Monger
];

const RETIRED_KEYS: [(u32, &str); 15] = [
    (5049, "Festive Winter Crate Key"),
    (5067, "Refreshing Summer Cooler Key"),
    (5072, "Naughty Winter Crate Key"),
    (5073, "Nice Winter Crate Key"),
    (5079, "Scorched Key"),
    (5081, "Fall Key"),
    (5628, "Eerie Key"),
    (5631, "Naughty Winter Crate Key 2012"),
    (5632, "Nice Winter Crate Key 2012"),
    (5713, "Spooky Key"),
    (5716, "Naughty Winter Crate Key 2013"),
    (5717, "Nice Winter Crate Key 2013"),
    (5762, "Limited Late Summer Crate Key"),
    (5791, "Naughty Winter Crate Key 2014"),
    (5792, "Nice Winter Crate Key 2014"),
];

const UNCRAFTABLE_KEYS: [u32; 4] = [5713, 5716, 5717, 5762];

const ANY_CRAFTABLE_KEYS: [u32; 2] = [5791, 5792];

pub(crate) const SALVAGED_CRATE: u32 = 5068;

const MULTI_SERIES_CRATES: [(u32, &[u32]); 4] = [
    (
        5022,
        &[
            1, 3, 7, 12, 13, 18, 19, 23, 26, 31, 34, 39, 43, 47, 54, 57, 75,
        ],
    ),
    (
        5041,
        &[
            2, 4, 8, 11, 14, 17, 20, 24, 27, 32, 37, 42, 44, 49, 56, 71, 76,
        ],
    ),
    (
        5045,
        &[5, 9, 10, 15, 16, 21, 25, 28, 29, 33, 38, 41, 45, 55, 59, 77],
    ),
    (SALVAGED_CRATE, &[30, 40, 50]),
];

const CRATES_WITHOUT_SERIES: [u32; 4] = [
    5737, // Mann Co. Stockpile Crate
    5738, // Mann Co. Stockpile Crate
    5739, // Mann Co. Audition Reel
    5760, // Mann Co. Director's Cut Reel
];

// Standardized to defindex 6527
pub(crate) const BASIC_KILLSTREAK_KITS: [u32; 26] = [
    5726, 5727, 5728, 5729, 5730, 5731, 5732, 5733, 5743, 5744, 5745, 5746, 5747, 5748, 5749, 5750,
    5751, 5793, 5794, 5795, 5796, 5797, 5798, 5799, 5800, 5801,
];

// Standardized to defindex 6522
const SPECIFIC_STRANGIFIERS: [u32; 16] = [
    5661, 5721, 5722, 5723, 5724, 5725, 5753, 5754, 5755, 5756, 5757, 5758, 5759, 5783, 5784, 5804,
];

// Standardized to defindex 20000
const STRANGIFIER_CHEMISTRY_SETS: [u32; 4] = [20001, 20005, 20008, 20009];

#[derive(Debug, Clone, Default)]
pub(crate) struct Variants {
    upgradeable: HashMap<String, u32>,
    promo: HashMap<String, u32>,
    not_promo: HashMap<String, u32>,
}

impl Variants {
    pub(crate) fn new(items: &IndexMap<u32, SchemaItem>) -> Self {
        let mut variants = Self::default();
        for item in items.values() {
            if !item.item_class.is_empty() && item.name.starts_with("Upgradeable ") {
                let class = item.item_class.clone();
                variants.upgradeable.insert(class, item.defindex);
            }
            let same_kind = if is_promo(item) {
                &mut variants.promo
            } else {
                &mut variants.not_promo
            };
            same_kind.insert(item.item_name.clone(), item.defindex);
        }
        variants
    }
}

fn is_promo(item: &SchemaItem) -> bool {
    item.name.starts_with("Promo ") && item.craft_class.as_deref() == Some("")
}

pub(crate) fn retired_key_name(defindex: u32) -> Option<&'static str> {
    let key = RETIRED_KEYS.iter().find(|key| key.0 == defindex)?;
    Some(key.1)
}

pub(crate) fn retired_key_defindex(name: &str) -> Option<u32> {
    let key = RETIRED_KEYS
        .iter()
        .find(|key| key.1.eq_ignore_ascii_case(name))?;
    Some(key.0)
}

pub(crate) fn exclusive_genuine(defindex: u32) -> Option<u32> {
    let pair = EXCLUSIVE_GENUINE.iter().find(|pair| pair.0 == defindex)?;
    Some(pair.1)
}

pub(crate) fn multi_series_crate(series: u32) -> Option<u32> {
    let (defindex, _) = MULTI_SERIES_CRATES
        .iter()
        .find(|(_, all)| all.contains(&series))?;
    Some(*defindex)
}

pub(crate) fn has_many_series(defindex: u32) -> bool {
    MULTI_SERIES_CRATES.iter().any(|&(id, _)| id == defindex)
}

impl Schema {
    /// Fixes an item object.
    pub fn fix_item(&self, item: &mut Item) {
        let Some(schema_item) = self.item_by_defindex(item.defindex) else {
            return;
        };

        // Stock weapons are named like TF_WEAPON_BAT
        let class = &schema_item.item_class;
        if !class.is_empty()
            && schema_item.name.contains(&class.to_uppercase())
            && let Some(&upgradeable) = self.variants.upgradeable.get(class)
        {
            item.defindex = upgradeable;
        }

        match schema_item.item_name.as_str() {
            "Mann Co. Supply Crate Key" => item.defindex = 5021,
            "Lugermorph" => item.defindex = 160,
            _ => {}
        }

        if BASIC_KILLSTREAK_KITS.contains(&item.defindex) {
            item.defindex = 6527;
        } else if item.defindex == 5738 {
            // Mann Co. Stockpile Crate
            item.defindex = 5737;
        } else if SPECIFIC_STRANGIFIERS.contains(&item.defindex) {
            item.defindex = 6522;
        } else if STRANGIFIER_CHEMISTRY_SETS.contains(&item.defindex) {
            item.defindex = 20000;
        }

        let name = &schema_item.item_name;
        let replacement = match (is_promo(schema_item), item.quality == GENUINE) {
            (true, false) => self.variants.not_promo.get(name),
            (false, true) => self.variants.promo.get(name),
            _ => None,
        };
        if let Some(&defindex) = replacement {
            item.defindex = defindex;
        }

        let has_own_series =
            has_many_series(item.defindex) && item.crateseries.is_some_and(|series| series != 0);
        if schema_item.item_class == "supply_crate"
            && !has_own_series
            && let Some(series) = self.crate_series(item.defindex)
        {
            item.crateseries = Some(series);
        }

        if item.effect.is_some() {
            if item.paintkit.is_none() {
                if item.quality == STRANGE {
                    item.quality2 = Some(STRANGE);
                    item.quality = UNUSUAL;
                }
            } else if item.quality2 == Some(STRANGE) || item.quality == UNUSUAL {
                item.quality = DECORATED;
            }
        }
    }

    /// Checks if the item exists in the schema.
    pub fn item_exists(&self, item: &Item) -> bool {
        let Some(schema_item) = self.item_by_defindex(item.defindex) else {
            return false;
        };

        // Items with default quality
        if matches!(schema_item.item_quality, 0 | 3 | 5 | 11)
            && item.quality != schema_item.item_quality
        {
            return false;
        }

        let is_genuine = item.quality == GENUINE;
        for (any_quality, genuine_only) in EXCLUSIVE_GENUINE {
            if (is_genuine && item.defindex == any_quality)
                || (!is_genuine && item.defindex == genuine_only)
            {
                return false;
            }
        }

        if retired_key_name(item.defindex).is_some()
            && !ANY_CRAFTABLE_KEYS.contains(&item.defindex)
            && item.craftable == UNCRAFTABLE_KEYS.contains(&item.defindex)
        {
            return false;
        }

        let is_crate = schema_item.item_class == "supply_crate";
        match item.crateseries {
            None if is_crate => {
                CRATES_WITHOUT_SERIES.contains(&item.defindex) && is_plain_crate(item)
            }
            None | Some(0) => true,
            Some(series) => {
                is_crate && is_plain_crate(item) && self.crate_has_series(item.defindex, series)
            }
        }
    }

    fn crate_has_series(&self, defindex: u32, series: u32) -> bool {
        match multi_series_crate(series).or_else(|| self.munition_crate(series)) {
            Some(expected) => defindex == expected,
            None => self.crate_series(defindex) == Some(series),
        }
    }
}

fn is_plain_crate(item: &Item) -> bool {
    let plain = Item {
        defindex: item.defindex,
        quality: UNIQUE,
        craftable: item.craftable,
        tradable: item.tradable,
        crateseries: item.crateseries,
        ..Item::default()
    };
    *item == plain
}
