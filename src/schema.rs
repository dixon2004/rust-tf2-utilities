use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fmt;
use std::hash::Hash;

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::canonical_combining_class;

use crate::checks::Variants;
use crate::names::NameTables;
use crate::vdf::{self, Value, VdfError};

pub(crate) const GENUINE: u32 = 1;
pub(crate) const UNUSUAL: u32 = 5;
pub(crate) const UNIQUE: u32 = 6;
pub(crate) const COLLECTORS: u32 = 14;
pub(crate) const DECORATED: u32 = 15;

pub(crate) const LEGACY_PAINT: u32 = 5801378;

const NOT_CRAFTABLE_WEAPONS: [u32; 19] = [
    266,   // Horseless Headless Horsemann's Headtaker
    452,   // Three-Rune Blade
    466,   // Maul
    474,   // Conscientious Objector
    572,   // Unarmed Combat
    574,   // Wanga Prick
    587,   // Apoco-Fists
    638,   // Sharp Dresser
    735,   // Sapper
    736,   // Sapper
    737,   // Construction PDA
    851,   // AWPer Hand
    880,   // Freedom Staff
    933,   // Ap-Sap
    939,   // Bat Outta Hell
    947,   // Quäckenbirdt
    1013,  // Ham Shank
    1152,  // Grappling Hook
    30474, // Nostromo Napalmer
];

const ALWAYS_CRAFTABLE_WEAPONS: [u32; 7] = [
    348,  // Sharpened Volcano Fragment
    349,  // Sun-on-a-Stick
    1178, // Dragon's Fury
    1179, // Thermal Thruster
    1180, // Gas Passer
    1181, // Hot Hand
    1190, // Second Banana
];

const NOT_STRANGE_PARTS: [&str; 41] = [
    "Ubers",
    "Übers",
    "Kill Assists",
    "Sentry Kills",
    "Sodden Victims",
    "Spies Shocked",
    "Heads Taken",
    "Humiliations",
    "Gifts Given",
    "Deaths Feigned",
    "Buildings Sapped",
    "Tickle Fights Won",
    "Opponents Flattened",
    "Food Items Eaten",
    "Banners Deployed",
    "Seconds Cloaked",
    "Health Dispensed to Teammates",
    "Teammates Teleported",
    "KillEaterEvent_UniquePlayerKills",
    "Points Scored",
    "Double Donks",
    "Teammates Whipped",
    "Wrangled Sentry Kills",
    "Carnival Kills",
    "Carnival Underworld Kills",
    "Carnival Games Won",
    "Contracts Completed",
    "Contract Points",
    "Contract Bonus Points",
    "Times Performed",
    "Kills and Assists during Invasion Event",
    "Kills and Assists on 2Fort Invasion",
    "Kills and Assists on Probed",
    "Kills and Assists on Byre",
    "Kills and Assists on Watergate",
    "Souls Collected",
    "Merasmissions Completed",
    "Halloween Transmutes Performed",
    "Power Up Canteens Used",
    "Contract Points Earned",
    "Contract Points Contributed To Friends",
];

pub(crate) const SKIN_PREFABS: [(&str, &str); 14] = [
    ("paintkit_weapon_pistol", "pistol"),
    ("paintkit_weapon_rocketlauncher", "rocket launcher"),
    ("paintkit_weapon_medigun", "medi gun"),
    ("paintkit_weapon_revolver", "revolver"),
    ("paintkit_weapon_stickybomb_launcher", "stickybomb launcher"),
    ("paintkit_weapon_sniperrifle", "sniper rifle"),
    ("paintkit_weapon_flamethrower", "flame thrower"),
    ("paintkit_weapon_minigun", "minigun"),
    ("paintkit_weapon_scattergun", "scattergun"),
    ("paintkit_weapon_shotgun", "shotgun"),
    ("paintkit_weapon_smg", "smg"),
    ("paintkit_weapon_grenadelauncher", "grenade launcher"),
    ("paintkit_weapon_wrench", "wrench"),
    ("paintkit_weapon_knife", "knife"),
];

/// Schema files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawSchema {
    pub overview: String,
    pub item_pages: Vec<String>,
    pub items_game: String,
    pub paintkits: String,
}

/// Schema item.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SchemaItem {
    pub defindex: u32,
    pub name: String,
    pub item_name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub item_type_name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub item_class: String,
    pub item_quality: u32,
    #[serde(default, deserialize_with = "null_as_default")]
    pub proper_name: bool,
    pub craft_class: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub used_by_classes: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub attributes: Vec<ItemAttribute>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub capabilities: Capabilities,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ItemAttribute {
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub class: String,
    #[serde(default, deserialize_with = "read_number")]
    pub value: Option<f64>,
}

impl ItemAttribute {
    fn whole_number(&self) -> Option<u32> {
        let value = self.value?.trunc();
        let fits = (0.0..=f64::from(u32::MAX)).contains(&value);
        fits.then_some(value as u32)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Capabilities {
    #[serde(default, deserialize_with = "null_as_default")]
    pub paintable: bool,
}

/// TF2 item schema.
#[derive(Debug, Clone)]
pub struct Schema {
    items: IndexMap<u32, SchemaItem>,
    defindex_by_name: IndexMap<String, u32>,
    attributes: IndexMap<u32, String>,
    strange_parts: IndexMap<String, u32>,
    munition_crates: HashMap<u32, u32>,

    qualities: IndexMap<String, u32>,
    effects: IndexMap<String, u32>,
    paintkits: IndexMap<String, u32>,
    paints: IndexMap<String, u32>,

    quality_names: IndexMap<u32, String>,
    effect_names: IndexMap<u32, String>,
    paintkit_names: IndexMap<u32, String>,
    paint_names: HashMap<u32, String>,

    quality_ids: IndexMap<String, u32>,
    effect_ids: IndexMap<String, u32>,
    paintkit_ids: IndexMap<String, u32>,
    paint_ids: HashMap<String, u32>,

    game: GameTables,
    pub(crate) names: NameTables,
    pub(crate) variants: Variants,
}

#[derive(Debug, Clone, Default)]
struct GameTables {
    crate_series: HashMap<u32, u32>,
    tool_targets: HashMap<u32, u32>,
    festivizable: HashSet<u32>,
    weapon_skins: HashMap<&'static str, HashMap<u32, u32>>,
}

impl Schema {
    /// Initializes the schema.
    pub fn new(raw: &RawSchema) -> Result<Self, SchemaError> {
        let mut game = read_items_game(&raw.items_game)?;

        let overview: Overview = parse_response("GetSchemaOverview", &raw.overview)?;
        let mut items = IndexMap::new();
        for page in &raw.item_pages {
            let page: ItemPage = parse_response("GetSchemaItems", page)?;
            for item in page.items {
                items.entry(item.defindex).or_insert(item);
            }
        }
        add_crate_series(&mut game.crate_series, &items);

        let qualities: IndexMap<String, u32> = overview
            .quality_ids()
            .map(|(name, id)| (name.to_string(), id))
            .collect();
        let effects = read_effects(&overview.particles);
        let paintkits = read_paintkits(&raw.paintkits)?;
        let paints = read_paints(&items);

        Ok(Self {
            defindex_by_name: index_item_names(&items),
            attributes: first_wins(
                overview
                    .attributes
                    .iter()
                    .map(|a| (a.defindex, a.name.clone())),
            ),
            munition_crates: read_munition_crates(&items),
            names: NameTables::new(&items, &qualities, &effects, &paintkits, &paints),
            variants: Variants::new(&items),

            quality_names: names_by_id(overview.quality_ids()),
            effect_names: names_by_id(overview.effect_ids()),
            paintkit_names: names_by_id(pairs(&paintkits)),
            paint_names: pairs(&paints)
                .map(|(name, color)| (color, name.to_string()))
                .collect(),

            quality_ids: ids_by_name(overview.quality_ids()),
            effect_ids: ids_by_name(overview.effect_ids()),
            paintkit_ids: ids_by_name(pairs(&paintkits)),
            paint_ids: pairs(&paints)
                .map(|(name, color)| (name.to_lowercase(), color))
                .collect(),

            strange_parts: read_strange_parts(overview.kill_eater_score_types),
            items,
            qualities,
            effects,
            paintkits,
            paints,
            game,
        })
    }

    /// Gets all schema items.
    pub fn items(&self) -> impl Iterator<Item = &SchemaItem> {
        self.items.values()
    }

    /// Gets schema item by defindex.
    pub fn item_by_defindex(&self, defindex: u32) -> Option<&SchemaItem> {
        self.items.get(&defindex)
    }

    /// Gets schema item by item name.
    pub fn item_by_name(&self, name: &str) -> Option<&SchemaItem> {
        self.item_by_defindex(*self.defindex_by_name.get(&name_key(name))?)
    }

    /// Gets the name and id of qualities.
    pub fn qualities(&self) -> &IndexMap<String, u32> {
        &self.qualities
    }

    /// Gets the name and id of particle effects.
    pub fn effects(&self) -> &IndexMap<String, u32> {
        &self.effects
    }

    /// Gets the id and name of unusual effects.
    pub fn effects_by_id(&self) -> &IndexMap<u32, String> {
        &self.effect_names
    }

    /// Gets the name and id of paint kits.
    pub fn paintkits(&self) -> &IndexMap<String, u32> {
        &self.paintkits
    }

    /// Gets the name and decimal numeral system of paints.
    pub fn paints(&self) -> &IndexMap<String, u32> {
        &self.paints
    }

    /// Gets quality name by id.
    pub fn quality_name(&self, id: u32) -> Option<&str> {
        self.quality_names.get(&id).map(String::as_str)
    }

    /// Gets effect name by id.
    pub fn effect_name(&self, id: u32) -> Option<&str> {
        self.effect_names.get(&id).map(String::as_str)
    }

    /// Gets skin name by id.
    pub fn paintkit_name(&self, id: u32) -> Option<&str> {
        self.paintkit_names.get(&id).map(String::as_str)
    }

    /// Gets paint name by decimal numeral system.
    pub fn paint_name(&self, decimal: u32) -> Option<&str> {
        self.paint_names.get(&decimal).map(String::as_str)
    }

    /// Gets quality id by name.
    pub fn quality_id(&self, name: &str) -> Option<u32> {
        self.quality_ids.get(&name.to_lowercase()).copied()
    }

    /// Gets effect id by name.
    pub fn effect_id(&self, name: &str) -> Option<u32> {
        self.effect_ids.get(&name.to_lowercase()).copied()
    }

    /// Gets skin id by name.
    pub fn paintkit_id(&self, name: &str) -> Option<u32> {
        self.paintkit_ids.get(&name.to_lowercase()).copied()
    }

    /// Gets paint decimal numeral system by name.
    pub fn paint_decimal(&self, name: &str) -> Option<u32> {
        self.paint_ids.get(&name.to_lowercase()).copied()
    }

    /// Gets attribute name by defindex.
    pub fn attribute_name(&self, defindex: u32) -> Option<&str> {
        self.attributes.get(&defindex).map(String::as_str)
    }

    /// Gets crate series number by defindex.
    pub fn crate_series(&self, defindex: u32) -> Option<u32> {
        self.game.crate_series.get(&defindex).copied()
    }

    /// Gets munition crate defindex by series number.
    pub fn munition_crate(&self, series: u32) -> Option<u32> {
        self.munition_crates.get(&series).copied()
    }

    /// Gets the target item's defindex for a tool (e.g. Strangifiers).
    pub fn tool_target(&self, defindex: u32) -> Option<u32> {
        self.game.tool_targets.get(&defindex).copied()
    }

    /// Checks whether an item can be festivized.
    pub fn is_festivizable(&self, defindex: u32) -> bool {
        self.game.festivizable.contains(&defindex)
    }

    /// Gets weapon skin defindex by weapon (e.g. `rocket launcher`) and paint kit.
    pub fn weapon_skin(&self, weapon: &str, paintkit: u32) -> Option<u32> {
        self.game.weapon_skins.get(weapon)?.get(&paintkit).copied()
    }

    /// Gets the paintable items.
    pub fn paintable_items(&self) -> impl Iterator<Item = &SchemaItem> {
        self.items().filter(|item| item.capabilities.paintable)
    }

    /// Gets the name and id of strange parts.
    pub fn strange_parts(&self) -> &IndexMap<String, u32> {
        &self.strange_parts
    }

    /// Gets the craftable weapons.
    pub fn craftable_weapons(&self) -> impl Iterator<Item = &SchemaItem> {
        self.items().filter(|item| {
            item.item_quality == UNIQUE
                && item.craft_class.as_deref() == Some("weapon")
                && !NOT_CRAFTABLE_WEAPONS.contains(&item.defindex)
        })
    }

    /// Gets the craftable weapons by class (e.g. `Scout`).
    pub fn craftable_weapons_for_class(&self, class: &str) -> impl Iterator<Item = &SchemaItem> {
        self.craftable_weapons()
            .filter(move |item| item.used_by_classes.iter().any(|name| name == class))
    }

    /// Gets the non-craftable weapons.
    pub fn uncraftable_weapons(&self) -> impl Iterator<Item = &SchemaItem> {
        self.craftable_weapons()
            .filter(|item| !ALWAYS_CRAFTABLE_WEAPONS.contains(&item.defindex))
    }
}

#[derive(Deserialize)]
struct Response<T> {
    result: T,
}

#[derive(Deserialize)]
struct ItemPage {
    items: Vec<SchemaItem>,
}

#[derive(Deserialize)]
struct Overview {
    qualities: IndexMap<String, u32>,
    #[serde(rename = "qualityNames")]
    quality_names: HashMap<String, Option<String>>,
    attributes: Vec<OverviewAttribute>,
    #[serde(rename = "attribute_controlled_attached_particles")]
    particles: Vec<Particle>,
    #[serde(default, deserialize_with = "null_as_default")]
    kill_eater_score_types: Vec<ScoreType>,
}

impl Overview {
    fn quality_ids(&self) -> impl Iterator<Item = (&str, u32)> {
        self.qualities.iter().filter_map(|(key, &id)| {
            let name = self.quality_names.get(key)?.as_deref()?;
            Some((name, id))
        })
    }

    fn effect_ids(&self) -> impl Iterator<Item = (&str, u32)> {
        self.particles.iter().map(|p| (p.name.as_str(), p.id))
    }
}

#[derive(Deserialize)]
struct OverviewAttribute {
    defindex: u32,
    #[serde(default, deserialize_with = "null_as_default")]
    name: String,
}

#[derive(Deserialize)]
struct Particle {
    id: u32,
    #[serde(default, deserialize_with = "null_as_default")]
    name: String,
}

#[derive(Deserialize)]
struct ScoreType {
    #[serde(rename = "type")]
    id: u32,
    #[serde(default, deserialize_with = "null_as_default")]
    type_name: String,
}

pub(crate) fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

fn read_number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Number(number) => number.as_f64(),
        serde_json::Value::String(text) => text.trim().parse().ok(),
        _ => None,
    })
}

fn parse_response<'a, T: Deserialize<'a>>(
    file: &'static str,
    text: &'a str,
) -> Result<T, SchemaError> {
    match serde_json::from_str::<Response<T>>(text) {
        Ok(response) => Ok(response.result),
        Err(error) => Err(SchemaError::Json { file, error }),
    }
}

fn read_effects(particles: &[Particle]) -> IndexMap<String, u32> {
    let mut effects = IndexMap::new();
    let mut previous = "";
    for particle in particles {
        let name = particle.name.as_str();
        if name != previous {
            effects.insert(name.to_string(), particle.id);

            let shorter = match name {
                "Eerie Orbiting Fire" => Some(("Orbiting Fire", 33)),
                "Nether Trail" => Some(("Ether Trail", 103)),
                "Refragmenting Reality" => Some(("Fragmenting Reality", 141)),
                _ => None,
            };
            if let Some((shorter_name, id)) = shorter {
                effects.shift_remove(shorter_name);
                effects.insert(shorter_name.to_string(), id);
            }
        }
        previous = name;
    }

    // Skip effects without a name
    effects.shift_remove("");
    effects
}

fn read_paintkits(text: &str) -> Result<IndexMap<String, u32>, SchemaError> {
    let text = without_nulls(text);
    let file = parse_game_file("tf_proto_obj_defs_english.txt", &text)?;
    let tokens = file
        .get("lang")
        .and_then(|lang| lang.as_map()?.get("Tokens")?.as_map())
        .ok_or(SchemaError::Missing(
            "paint kit names in tf_proto_obj_defs_english.txt",
        ))?;

    let mut paintkits = Vec::new();
    for (key, value) in tokens {
        let key: Vec<&str> = key.split(' ').next().unwrap_or("").split('_').collect();
        let (["9", id, _], Some(name)) = (key.as_slice(), value.as_text()) else {
            continue;
        };
        // Skip names like 100: (Unused) Red Rock Roscoe
        let unnamed = name.is_empty() || name.starts_with(&format!("{id}:"));
        if let Ok(id) = id.parse::<u32>()
            && !unnamed
        {
            paintkits.push((name.to_string(), id));
        }
    }

    paintkits.sort_by_key(|&(_, id)| id);
    Ok(first_wins(paintkits.into_iter()))
}

fn read_paints(items: &IndexMap<u32, SchemaItem>) -> IndexMap<String, u32> {
    let mut paints = IndexMap::new();
    for item in items.values() {
        if item.name.contains("Paint Can")
            && item.name != "Paint Can"
            && let Some(attribute) = item.attributes.first()
            && let Some(color) = attribute.whole_number()
        {
            paints.insert(item.item_name.clone(), color);
        }
    }
    paints.insert("Legacy Paint".to_string(), LEGACY_PAINT);
    paints
}

fn read_munition_crates(items: &IndexMap<u32, SchemaItem>) -> HashMap<u32, u32> {
    items
        .values()
        .filter(|item| item.item_name == "Mann Co. Supply Munition")
        .filter_map(|item| Some((item.attributes.first()?.whole_number()?, item.defindex)))
        .collect()
}

fn read_strange_parts(score_types: Vec<ScoreType>) -> IndexMap<String, u32> {
    score_types
        .into_iter()
        // Exclude repeated Kills
        .filter(|t| t.id != 0 && t.id != 97 && !t.type_name.is_empty())
        .filter(|t| !NOT_STRANGE_PARTS.contains(&t.type_name.as_str()))
        .map(|t| (t.type_name, t.id))
        .collect()
}

fn add_crate_series(crate_series: &mut HashMap<u32, u32>, items: &IndexMap<u32, SchemaItem>) {
    for item in items.values() {
        let series = item
            .attributes
            .iter()
            .find(|attribute| attribute.name == "set supply crate series")
            .and_then(ItemAttribute::whole_number);
        if let Some(series) = series {
            crate_series.entry(item.defindex).or_insert(series);
        }
    }
}

fn read_items_game(text: &str) -> Result<GameTables, SchemaError> {
    let mut tables = GameTables::default();
    let text = without_nulls(text);
    let file = parse_game_file("items_game.txt", &text)?;
    let game_items = file
        .get("items_game")
        .and_then(|game| game.as_map()?.get("items")?.as_map())
        .ok_or(SchemaError::Missing("items in items_game.txt"))?;

    for (key, value) in game_items {
        let (Ok(defindex), Some(item)) = (key.parse::<u32>(), value.as_map()) else {
            continue;
        };
        let section = |name: &str| item.get(name).and_then(|section| section.as_map());
        let static_number =
            |name: &str| -> Option<u32> { parse_number(section("static_attrs")?.get(name)?) };

        if let Some(series) = static_number("set supply crate series") {
            tables.crate_series.insert(defindex, series);
        }

        let target = static_number("tool target item").or_else(|| {
            let attribute = section("attributes")?.get("tool target item")?.as_map()?;
            parse_number(attribute.get("value")?)
        });
        if let Some(target) = target {
            tables.tool_targets.insert(defindex, target);
        }

        let festivizable =
            section("tags").and_then(|tags| tags.get("can_be_festivized")?.as_text());
        if festivizable == Some("1") {
            tables.festivizable.insert(defindex);
        }

        let prefab = item.get("prefab").and_then(|prefab| prefab.as_text());
        let weapon = SKIN_PREFABS.iter().find(|(name, _)| Some(*name) == prefab);
        if let (Some((_, weapon)), Some(paintkit)) =
            (weapon, static_number("paintkit_proto_def_index"))
        {
            let skins = tables.weapon_skins.entry(weapon).or_default();
            skins.insert(paintkit, defindex);
        }
    }

    Ok(tables)
}

pub(crate) fn has_searchable_name(item: &SchemaItem) -> bool {
    // Skip stock weapons and the second Name Tag (2093)
    item.item_quality != 0 && item.defindex != 2093 && !item.item_name.is_empty()
}

fn index_item_names(items: &IndexMap<u32, SchemaItem>) -> IndexMap<String, u32> {
    first_wins(
        items
            .values()
            .filter(|item| has_searchable_name(item))
            .map(|item| (name_key(&item.item_name), item.defindex)),
    )
}

pub(crate) fn lower_without_accents(name: &str) -> String {
    let name = name.to_lowercase();
    if name.is_ascii() {
        return name;
    }
    name.nfd()
        .filter(|&c| canonical_combining_class(c) == 0)
        .collect()
}

fn name_key(name: &str) -> String {
    let mut key = lower_without_accents(name);
    while key.contains("the ") {
        key = key.replacen("the ", "", 1).trim().to_string();
    }
    key
}

fn parse_game_file<'a>(file: &'static str, text: &'a str) -> Result<vdf::Map<'a>, SchemaError> {
    vdf::parse(text).map_err(|error| SchemaError::Vdf { file, error })
}

fn parse_number(value: &Value) -> Option<u32> {
    value.as_text()?.trim().parse().ok()
}

fn without_nulls(text: &str) -> Cow<'_, str> {
    if text.contains('\0') {
        Cow::Owned(text.replace('\0', ""))
    } else {
        Cow::Borrowed(text)
    }
}

fn pairs(ids: &IndexMap<String, u32>) -> impl Iterator<Item = (&str, u32)> {
    ids.iter().map(|(name, &id)| (name.as_str(), id))
}

fn names_by_id<'a>(pairs: impl Iterator<Item = (&'a str, u32)>) -> IndexMap<u32, String> {
    first_wins(pairs.map(|(name, id)| (id, name.to_string())))
}

fn ids_by_name<'a>(pairs: impl Iterator<Item = (&'a str, u32)>) -> IndexMap<String, u32> {
    first_wins(pairs.map(|(name, id)| (name.to_lowercase(), id)))
}

fn first_wins<K: Eq + Hash, V>(pairs: impl Iterator<Item = (K, V)>) -> IndexMap<K, V> {
    let mut map = IndexMap::new();
    for (key, value) in pairs {
        map.entry(key).or_insert(value);
    }
    map
}

/// Error when the schema can't be initialized.
#[derive(Debug)]
#[non_exhaustive]
pub enum SchemaError {
    Json {
        file: &'static str,
        error: serde_json::Error,
    },
    Vdf {
        file: &'static str,
        error: VdfError,
    },
    Missing(&'static str),
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json { file, error } => write!(f, "{file} could not be read: {error}"),
            Self::Vdf { file, error } => write!(f, "{file} could not be read: {error}"),
            Self::Missing(part) => write!(f, "there are no {part}"),
        }
    }
}

impl Error for SchemaError {}
