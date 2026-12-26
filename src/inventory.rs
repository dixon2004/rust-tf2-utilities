use std::error::Error;
use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::checks::{BASIC_KILLSTREAK_KITS, has_many_series};
use crate::names::{KILLSTREAK_KITS, KILLSTREAKS, STRANGIFIER, UNUSUALIFIER, WEARS};
use crate::schema::{
    COLLECTORS, DECORATED, LEGACY_PAINT, Schema, UNIQUE, UNUSUAL, null_as_default,
};
use crate::sku::{Item, STRANGE, is_number};

const OUTPUT_HEADER: &str =
    "You will receive all of the following outputs once all of the inputs are fulfilled.";

const LEGACY_PAINT_ICON: &str = "SLcfMQEs5nqWSMU5OD2NwHzHZdmi";

/// Steam Community inventory item description.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct InventoryItem {
    #[serde(default, deserialize_with = "null_as_default")]
    pub market_hash_name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    #[serde(rename = "type", default, deserialize_with = "null_as_default")]
    pub item_type: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub icon_url: String,
    #[serde(default, deserialize_with = "read_flag")]
    pub tradable: bool,
    #[serde(default, deserialize_with = "read_objects")]
    pub actions: Vec<ItemAction>,
    #[serde(default, deserialize_with = "read_objects")]
    pub tags: Vec<ItemTag>,
    #[serde(default, deserialize_with = "read_descriptions")]
    pub descriptions: Option<Vec<ItemDescription>>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct ItemAction {
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub link: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct ItemTag {
    #[serde(default, deserialize_with = "null_as_default")]
    pub category: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub category_name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub localized_tag_name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct ItemDescription {
    #[serde(default, deserialize_with = "null_as_default")]
    pub value: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub color: String,
}

impl InventoryItem {
    fn has_in_name(&self, text: &str) -> bool {
        self.market_hash_name.contains(text)
    }

    fn tag(&self, category: &str) -> &str {
        match self.tags.iter().find(|tag| tag.category == category) {
            Some(tag) if tag.localized_tag_name.is_empty() => &tag.name,
            Some(tag) => &tag.localized_tag_name,
            None => "",
        }
    }

    fn defindex(&self) -> Result<u32, InventoryError> {
        let wiki = self
            .actions
            .iter()
            .find(|action| action.name == "Item Wiki Page...");
        match wiki.and_then(|action| digits_after(&action.link, "id=")) {
            Some(digits) => parse_number(digits),
            None => Ok(0),
        }
    }

    fn killstreak(&self) -> u32 {
        if self.has_in_name("Professional Killstreak ") {
            3
        } else if self.has_in_name("Specialized Killstreak ") {
            2
        } else if self.has_in_name("Killstreak ") {
            1
        } else {
            0
        }
    }

    fn wear(&self) -> Option<u32> {
        let exterior = self.tag("Exterior");
        let index = WEARS.iter().position(|&wear| wear == exterior)?;
        Some(index as u32 + 1)
    }

    fn crate_series(&self, defindex: u32) -> Result<Option<u32>, InventoryError> {
        if !has_many_series(defindex) || !self.has_in_name("Mann Co. Supply Crate Series #") {
            return Ok(None);
        }
        let series = self
            .market_hash_name
            .replace("Salvaged ", "")
            .replace("Mann Co. Supply Crate Series #", "");
        parse_number(series.trim()).map(Some)
    }
}

impl Schema {
    /// Converts a Steam Community inventory item description into an item object.
    pub fn item_from_inventory(&self, source: &InventoryItem) -> Result<Item, InventoryError> {
        let name = &source.market_hash_name;
        if name.is_empty() {
            return Err(InventoryError::MissingName);
        }

        let defindex = source.defindex()?;
        let quality = self.quality_id(source.tag("Quality"));
        let mut item = Item {
            defindex,
            quality: quality.unwrap_or(0),
            tradable: source.tradable,
            killstreak: source.killstreak(),
            australium: quality == Some(STRANGE) && source.has_in_name("Australium "),
            festive: source.has_in_name("Festivized "),
            wear: source.wear(),
            craftnumber: self.read_craft_number(source, defindex)?,
            crateseries: source.crate_series(defindex)?,
            ..Item::default()
        };

        let has_stat_clock = self.read_descriptions(source, &mut item);
        set_elevated_quality(source, &mut item, has_stat_clock);
        if item.target.is_none() {
            item.target = self.find_tool_target(name, defindex)?;
        }
        if item.crateseries.is_none() {
            self.fix_item(&mut item);
        }

        if quality.is_none() && item.quality == 0 {
            return Err(InventoryError::UnknownQuality(name.clone()));
        }
        Ok(item)
    }

    fn read_craft_number(
        &self,
        source: &InventoryItem,
        defindex: u32,
    ) -> Result<Option<u32>, InventoryError> {
        // Ignore Gentle Manne's Service Medal: craft number (229) != medal number (133)
        let can_have_number = self
            .item_by_defindex(defindex)
            .is_some_and(|item| item.item_class != "supply_crate" && defindex != 121);
        if !can_have_number {
            return Ok(None);
        }

        // Skip names like ETF2L Ultiduo #1 Gold Medal
        let name = &source.name;
        digits_after(name, "#")
            .and_then(|digits| name.get(name.len() - digits.len()..))
            .map(str::trim)
            .filter(|number| is_number(number))
            .map(parse_number)
            .transpose()
    }

    fn read_descriptions(&self, source: &InventoryItem, item: &mut Item) -> bool {
        let Some(lines) = &source.descriptions else {
            return false;
        };

        let mut has_stat_clock = false;
        let mut is_unusual_case = false;
        let mut has_collection = false;
        let mut found_effect = false;
        let mut found_paint = false;
        let mut skin = None;
        let mut output = None;

        for (index, line) in lines.iter().enumerate() {
            let text = line.value.as_str();

            if text == "( Not Usable in Crafting )" {
                item.craftable = false;
            } else if text == "Strange Stat Clock Attached" {
                has_stat_clock = true;
            } else if text == "Case Global Unusual Effect(s)" {
                is_unusual_case = true;
            } else if !found_effect
                && !is_unusual_case
                && let Some(effect) = text.strip_prefix("★ Unusual Effect: ")
            {
                found_effect = true;
                item.effect = self.effect_id(effect);
            } else if item.wear.is_some() && !has_collection && text.ends_with("Collection") {
                has_collection = true;
            } else if has_collection
                && skin.is_none()
                && let Some(marked) = text.strip_prefix(['✔', '★'])
            {
                skin = Some(marked.replacen(" War Paint", "", 1).trim().to_string());
            } else if text == OUTPUT_HEADER {
                output = lines.get(index + 1);
            } else if !found_paint && text.starts_with("Paint Color: ") && line.color == "756b5e" {
                found_paint = true;
                item.paint = self.paint_decimal(text.replace("Paint Color: ", "").trim());
            }
        }

        if let Some(skin) = skin {
            item.paintkit = self.find_paintkit(&skin, item.defindex);
        } else if has_collection && source.has_in_name("Red Rock Roscoe Pistol") {
            item.paintkit = Some(0);
        }

        if let Some(output) = output {
            self.read_output(&output.value, item);
        }

        if !found_paint
            && !source.item_type.contains("Tool")
            && source.icon_url.contains(LEGACY_PAINT_ICON)
        {
            item.paint = Some(LEGACY_PAINT);
        }

        has_stat_clock
    }

    fn find_paintkit(&self, skin: &str, defindex: u32) -> Option<u32> {
        match self.item_by_defindex(defindex) {
            Some(weapon) if !skin.contains("Mk.I") => {
                self.paintkit_id(skin.replace(&weapon.item_type_name, "").trim())
            }
            _ => self.paintkit_id(skin),
        }
    }

    fn read_output(&self, output: &str, item: &mut Item) {
        if item.killstreak > 0 {
            let level = item.killstreak as usize - 1;
            let target = output
                .replacen(KILLSTREAKS[level], "", 1)
                .replacen("Kit", "", 1);
            item.target = self.defindex_by_name(&target);
            item.output = Some(KILLSTREAK_KITS[level]);
            item.output_quality = Some(UNIQUE);
        } else if output.contains(" Strangifier") {
            item.target = self.defindex_by_name(&output.replacen("Strangifier", "", 1));
            item.output = Some(STRANGIFIER);
            item.output_quality = Some(UNIQUE);
        } else if output.contains("Collector's") {
            item.output = self.defindex_by_name(&output.replacen("Collector's", "", 1));
            item.output_quality = Some(COLLECTORS);
        }
    }

    fn find_tool_target(&self, name: &str, defindex: u32) -> Result<Option<u32>, InventoryError> {
        if defindex == 0 {
            return Err(InventoryError::MissingDefindex(name.to_string()));
        }
        if name.contains("Strangifier") {
            return self
                .tool_target(defindex)
                .or_else(|| self.defindex_by_name(&name.replacen("Strangifier", "", 1)))
                .ok_or_else(|| InventoryError::UnknownTarget(name.to_string()))
                .map(Some);
        }

        let [basic_kit, specialized_kit, professional_kit] = KILLSTREAK_KITS;
        if defindex == basic_kit || BASIC_KILLSTREAK_KITS.contains(&defindex) {
            let target = without_ends(name, "Killstreak", "Kit")
                .and_then(|target| self.defindex_by_name(&target.replacen("Killstreak", "", 1)));
            return Ok(target);
        }
        let target = if defindex == specialized_kit {
            without_ends(name, "Specialized Killstreak", "Kit")
        } else if defindex == professional_kit {
            without_ends(name, "Professional Killstreak", "Kit")
        } else if defindex == UNUSUALIFIER {
            without_ends(name, "Unusual", "Unusualifier")
        } else {
            return Ok(None);
        };
        Ok(target.and_then(|target| self.defindex_by_name(target)))
    }

    fn defindex_by_name(&self, name: &str) -> Option<u32> {
        self.item_by_name(name.trim()).map(|item| item.defindex)
    }
}

fn set_elevated_quality(source: &InventoryItem, item: &mut Item, has_stat_clock: bool) {
    let item_type = source.item_type.as_str();
    let is_strange_unusual_hat = source.tag("Type") == "Cosmetic"
        && item.quality == UNUSUAL
        && item_type.contains("Strange")
        && item_type.contains("Points Scored");
    let has_strange_type = item_type
        .strip_prefix("Limited ")
        .unwrap_or(item_type)
        .starts_with("Strange");
    let is_elevated = has_strange_type && item.quality != STRANGE;
    if !has_stat_clock && !is_strange_unusual_hat && !is_elevated {
        return;
    }

    if item.paintkit.is_some() {
        let has_grade = source
            .tags
            .iter()
            .any(|tag| tag.category == "Rarity" && tag.category_name == "Grade");
        if source.tag("Type") == "War Paint" || !has_grade {
            item.quality = STRANGE;
            return;
        }
        if item.quality == STRANGE {
            item.quality = DECORATED;
        }
    }
    item.quality2 = Some(STRANGE);
}

fn without_ends<'a>(name: &'a str, first: &str, last: &str) -> Option<&'a str> {
    name.get(first.len()..name.len().checked_sub(last.len())?)
}

fn digits_after<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    text.split(marker)
        .skip(1)
        .map(|rest| {
            let end = rest.find(|c: char| !c.is_ascii_digit());
            &rest[..end.unwrap_or(rest.len())]
        })
        .find(|digits| !digits.is_empty())
}

fn parse_number(text: &str) -> Result<u32, InventoryError> {
    text.parse()
        .map_err(|_| InventoryError::InvalidNumber(text.to_string()))
}

fn read_flag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(!value.is_null() && value != false && value != 0 && value != "")
}

// Steam can send "" for an empty list
fn read_objects<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    objects_from(Value::deserialize(deserializer)?)
        .unwrap_or_else(|| Ok(Vec::new()))
        .map_err(serde::de::Error::custom)
}

fn read_descriptions<'de, D>(deserializer: D) -> Result<Option<Vec<ItemDescription>>, D::Error>
where
    D: Deserializer<'de>,
{
    objects_from(Value::deserialize(deserializer)?)
        .transpose()
        .map_err(serde::de::Error::custom)
}

fn objects_from<T: DeserializeOwned>(value: Value) -> Option<serde_json::Result<Vec<T>>> {
    let Value::Array(entries) = value else {
        return None;
    };
    let objects = entries.into_iter().filter(Value::is_object).collect();
    Some(serde_json::from_value(objects))
}

/// Error when an inventory item can't be converted.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum InventoryError {
    MissingName,
    MissingDefindex(String),
    UnknownQuality(String),
    UnknownTarget(String),
    InvalidNumber(String),
}

impl fmt::Display for InventoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingName => write!(f, "the item has no market_hash_name"),
            Self::MissingDefindex(name) => write!(f, "{name} has no defindex"),
            Self::UnknownQuality(name) => write!(f, "{name} has no known quality"),
            Self::UnknownTarget(name) => write!(f, "the target of {name} is not in the schema"),
            Self::InvalidNumber(text) => write!(f, "\"{text}\" is not a valid number"),
        }
    }
}

impl Error for InventoryError {}
