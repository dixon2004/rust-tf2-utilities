use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;

use crate::checks::{
    SALVAGED_CRATE, exclusive_genuine, multi_series_crate, retired_key_defindex, retired_key_name,
};
use crate::schema::{
    COLLECTORS, DECORATED, GENUINE, SKIN_PREFABS, Schema, SchemaItem, UNIQUE, UNUSUAL,
    has_searchable_name, lower_without_accents,
};
use crate::sku::{Item, STRANGE, is_number, is_valid_sku};

pub(crate) const UNUSUALIFIER: u32 = 9258;
pub(crate) const STRANGIFIER: u32 = 6522;

pub(crate) const KILLSTREAK_KITS: [u32; 3] = [6527, 6523, 6526];

pub(crate) const WEARS: [&str; 5] = [
    "Factory New",
    "Minimal Wear",
    "Field-Tested",
    "Well-Worn",
    "Battle Scarred",
];

pub(crate) const KILLSTREAKS: [&str; 3] = [
    "Killstreak",
    "Specialized Killstreak",
    "Professional Killstreak",
];

const STRANGE_TOOLS: [&str; 5] = [
    "strange part:",
    "strange cosmetic part:",
    "strange filter:",
    "strange count transfer tool",
    "strange bacon grease",
];

const CHEMISTRY_SET_SERIES_1: [u32; 13] = [
    647, // All-Father
    828, // Archimedes
    776, // Bird-Man of Aberdeen
    451, // Bonk Boy
    103, // Camera Beard
    446, // Fancy Dress Uniform
    541, // Merc's Pride Scarf
    733, // RoBro 3000
    387, // Sight for Sore Eyes
    486, // Summer Shades
    386, // Teddy Roosebelt
    757, // Toss-Proof Towel
    393, // Villain's Veil
];
const CHEMISTRY_SET_SERIES_2: [u32; 9] = [
    30132, // Blood Banker
    707,   // Boston Boom-Bringer
    30073, // Dark Age Defender
    878,   // Foppish Physician
    440,   // Lord Cockswain's Novelty Mutton Chops and Pipe
    645,   // Outback Intellectual
    343,   // Professor Speks
    643,   // Sandvich Safe
    336,   // Stockbroker's Scarf
];

#[derive(Debug, Clone)]
pub(crate) struct NameTables {
    qualities: Vec<(String, u32)>,
    effects: Vec<(String, u32)>,
    effect_letters: Vec<u32>,
    paintkits: Vec<(String, u32)>,
    paints: Vec<(String, u32)>,
    // Example: Haunted Ghosts, Haunted Hat, Vintage Tyrolean
    names_with_quality: Vec<String>,
    // Example: Haunted Ghosts, Pumpkin Patch, Stardust
    effects_in_paintkits: HashSet<String>,
    war_paints: HashMap<u32, u32>,
}

impl NameTables {
    pub(crate) fn new(
        items: &IndexMap<u32, SchemaItem>,
        qualities: &IndexMap<String, u32>,
        effects: &IndexMap<String, u32>,
        paintkits: &IndexMap<String, u32>,
        paints: &IndexMap<String, u32>,
    ) -> Self {
        let qualities = lowercase(qualities);
        let effects = lowercase(effects);
        let paintkits = lowercase(paintkits);

        let mut names_with_quality = HashSet::new();
        for (name, _) in effects.iter().chain(&paintkits) {
            let has_quality = qualities.iter().any(|(quality, _)| name.contains(quality));
            if has_quality && name != "community sparkle" {
                names_with_quality.insert(name.clone());
            }
        }

        for item in items.values().filter(|item| has_searchable_name(item)) {
            let name = lower_without_accents(&item.item_name);
            let has_quality = qualities
                .iter()
                .any(|(quality, _)| name.starts_with(quality));
            if has_quality
                && !is_strange_tool(&name)
                && !name.contains("unusualifier")
                && !name.contains("strange part")
            {
                names_with_quality.insert(name);
            }
        }
        let mut names_with_quality: Vec<String> = names_with_quality.into_iter().collect();
        names_with_quality.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));

        let effects_in_paintkits = effects
            .iter()
            .filter(|(effect, _)| paintkits.iter().any(|(kit, _)| kit.contains(effect)))
            .map(|(effect, _)| effect.clone())
            .collect();

        let mut war_paints = HashMap::new();
        for item in items.values() {
            let paintkit = item.name.strip_prefix("Paintkit ");
            if let Some(paintkit) = paintkit.and_then(|id| id.parse().ok()) {
                war_paints.entry(paintkit).or_insert(item.defindex);
            }
        }

        Self {
            qualities,
            effect_letters: effects
                .iter()
                .map(|(effect, _)| letter_bits(effect))
                .collect(),
            effects,
            paintkits,
            paints: lowercase(paints),
            names_with_quality,
            effects_in_paintkits,
            war_paints,
        }
    }
}

fn lowercase(ids: &IndexMap<String, u32>) -> Vec<(String, u32)> {
    ids.iter()
        .map(|(name, &id)| (name.to_lowercase(), id))
        .collect()
}

fn letter_bits(text: &str) -> u32 {
    text.bytes()
        .filter(u8::is_ascii_lowercase)
        .fold(0, |bits, letter| bits | 1 << (letter - b'a'))
}

fn is_strange_tool(lower_name: &str) -> bool {
    STRANGE_TOOLS.iter().any(|tool| lower_name.contains(tool))
}

/// Options for the name of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameOptions {
    /// Put "The" in front of a proper name.
    pub proper: bool,
    /// Put `|` between the skin and the weapon.
    pub pipe_for_skin: bool,
    /// Use the Steam Community Market format.
    pub market: bool,
}

impl Default for NameOptions {
    fn default() -> Self {
        Self {
            proper: true,
            pipe_for_skin: false,
            market: false,
        }
    }
}

impl Schema {
    /// Gets an item from its name.
    pub fn item_from_name(&self, name: &str) -> Option<Item> {
        NameReader::new(self, name).read()
    }

    /// Gets the SKU of an item from its name.
    pub fn sku_from_name(&self, name: &str) -> Option<String> {
        self.item_from_name(name).map(|item| item.to_sku())
    }

    /// Gets the name of an item from its SKU.
    pub fn name_from_sku(&self, sku: &str) -> Option<String> {
        if !is_valid_sku(sku) {
            return None;
        }
        self.name(&Item::from_sku(sku).ok()?)
    }

    /// Gets a schema item by SKU.
    pub fn item_by_sku(&self, sku: &str) -> Option<&SchemaItem> {
        self.item_by_defindex(Item::from_sku(sku).ok()?.defindex)
    }

    /// Gets the name of an item.
    pub fn name(&self, item: &Item) -> Option<String> {
        self.name_with(item, NameOptions::default())
    }

    /// Gets the name of an item with options.
    pub fn name_with(&self, item: &Item, options: NameOptions) -> Option<String> {
        let schema_item = self.item_by_defindex(item.defindex)?;
        let item_name = |defindex| Some(self.item_by_defindex(defindex)?.item_name.as_str());
        let effect = nonzero(item.effect);
        let quality2 = nonzero(item.quality2);
        let target = nonzero(item.target);
        let output = nonzero(item.output);
        let market = options.market;

        let mut parts: Vec<&str> = Vec::new();

        if let Some(quality) = nonzero(item.output_quality).filter(|&q| q != UNIQUE) {
            parts.push(self.quality_name(quality)?);
        }
        if !market && !item.tradable {
            parts.push("Non-Tradable");
        }
        if !market && !item.craftable {
            parts.push("Non-Craftable");
        }

        let elevated;
        if let Some(quality2) = quality2 {
            let is_skin = item.wear.is_some() || item.paintkit.is_some();
            let mark = if is_skin && !market { "(e)" } else { "" };
            elevated = format!("{}{mark}", self.quality_name(quality2)?);
            parts.push(&elevated);
        }

        let shows_quality = match item.quality {
            UNIQUE => quality2.is_some(),
            UNUSUAL => effect.is_none() || market,
            DECORATED => false,
            _ => true,
        };
        if shows_quality || schema_item.item_quality == UNUSUAL {
            parts.push(self.quality_name(item.quality)?);
        }

        if let Some(effect) = effect
            && !market
        {
            parts.push(self.effect_name(effect)?);
        }
        if item.festive {
            parts.push("Festivized");
        }
        if item.killstreak > 0 {
            parts.push(KILLSTREAKS.get(item.killstreak as usize - 1)?);
        }
        if let Some(target) = target {
            parts.push(item_name(target)?);
        }
        if let Some(output) = output {
            parts.push(item_name(output)?);
        }
        if item.australium {
            parts.push("Australium");
        }
        if let Some(paintkit) = item.paintkit {
            parts.push(self.paintkit_name(paintkit)?);
            if options.pipe_for_skin {
                parts.push("|");
            }
        }
        if parts.is_empty() && options.proper && schema_item.proper_name {
            parts.push("The");
        }
        parts.push(retired_key_name(item.defindex).unwrap_or(&schema_item.item_name));

        let mut name = parts.join(" ");

        if let Some(wear) = nonzero(item.wear) {
            name += &format!(" ({})", WEARS.get(wear as usize - 1)?);
        }

        if let Some(series) = nonzero(item.crateseries) {
            let attribute = schema_item.attributes.first();
            if !market {
                name += &format!(" #{series}");
            } else if attribute.is_some_and(|a| a.class == "supply_crate_series") {
                name += &format!(" Series %23{series}");
            }
        } else if let Some(number) = nonzero(item.craftnumber) {
            name += &format!(" #{number}");
        }

        if let Some(paint) = nonzero(item.paint)
            && !market
        {
            name += &format!(" (Paint: {})", self.paint_name(paint)?);
        }

        if market {
            if schema_item.item_name == "Chemistry Set"
                && output == Some(STRANGIFIER)
                && let Some(series) = target.and_then(chemistry_set_series)
            {
                name += &format!(" Series %23{series}");
            }
            if item.quality == DECORATED && item.wear.is_some() && item.effect.is_some() {
                name.insert_str(0, "Unusual ");
            }
        }

        Some(name)
    }
}

fn nonzero(number: Option<u32>) -> Option<u32> {
    number.filter(|&n| n != 0)
}

fn chemistry_set_series(target: u32) -> Option<u32> {
    if CHEMISTRY_SET_SERIES_1.contains(&target) {
        Some(1)
    } else if CHEMISTRY_SET_SERIES_2.contains(&target) {
        Some(2)
    } else if matches!(target, 30336..=30369 | 30371..=30379) {
        Some(3)
    } else {
        None
    }
}

struct NameReader<'a> {
    schema: &'a Schema,
    name: String,
    defindex: Option<u32>,
    quality: Option<u32>,
    item: Item,
    is_explicit_elevated_strange: bool,
}

impl<'a> NameReader<'a> {
    fn new(schema: &'a Schema, name: &str) -> Self {
        Self {
            schema,
            name: name
                .to_lowercase()
                .replace("uncraftable", "non-craftable")
                .replace("noncraftable", "non-craftable"),
            defindex: None,
            quality: None,
            item: Item::default(),
            is_explicit_elevated_strange: false,
        }
    }

    fn read(mut self) -> Option<Item> {
        self.read_parts();
        Some(Item {
            defindex: self.defindex?,
            quality: self.quality?,
            ..self.item
        })
    }

    fn read_parts(&mut self) -> Option<()> {
        match self.name.as_str() {
            "unusualifier" => return self.set_item(UNUSUALIFIER, UNIQUE),
            "strange part" => return self.set_item(5999, UNIQUE),
            name if is_strange_tool(name) => return self.read_strange_tool(),
            _ => {}
        }

        self.read_wear();
        self.read_flags();
        if self.name.contains("unusualifier") {
            return self.read_unusualifier();
        }
        self.read_killstreak();
        self.read_australium_and_festive();
        self.read_quality();
        self.read_effect();

        if self.item.wear.is_some() {
            self.read_paintkit();
            self.defindex = self.find_weapon_skin();
            if self.defindex.is_some() {
                return Some(());
            }
        }

        self.read_paint();
        self.read_tool()?;
        if self.defindex.is_some() {
            return Some(());
        }

        if let Some(paintkit) = self.item.paintkit
            && self.name.contains("war paint")
        {
            self.set_default_quality(DECORATED);
            self.defindex = self.schema.names.war_paints.get(&paintkit).copied();
            return Some(());
        }
        self.read_other_item()
    }

    fn take(&mut self, text: &str) -> bool {
        let found = self.name.contains(text);
        if found {
            self.remove(text);
        }
        found
    }

    fn remove(&mut self, text: &str) {
        self.name = self.name.replace(text, "").trim().to_string();
    }

    fn take_first(&mut self, text: &str) {
        self.name = self.name.replacen(text, "", 1).trim().to_string();
    }

    fn find_item(&self) -> Option<&'a SchemaItem> {
        self.schema.item_by_name(&self.name)
    }

    fn is_item_name(&self, name: &str) -> bool {
        let (name, paint) = name.split_once("(paint: ").unwrap_or((name, ""));
        let after_paint = paint.split_once(')').map_or("", |(_, after)| after);
        let name = format!("{name}{after_paint}");
        let name = name.trim();
        if self.schema.item_by_name(name).is_some() {
            return true;
        }
        name.rsplit_once('#').is_some_and(|(name, number)| {
            let number = number.trim();
            is_number(number) && self.schema.item_by_name(name.trim()).is_some()
        })
    }

    fn set_item(&mut self, defindex: u32, quality: u32) -> Option<()> {
        self.defindex = Some(defindex);
        self.quality = Some(quality);
        Some(())
    }

    fn set_default_quality(&mut self, quality: u32) {
        self.quality = nonzero(self.quality).or(Some(quality));
    }

    fn set_primary_quality(&mut self, quality: u32) {
        self.item.quality2 = self.item.quality2.or(self.quality);
        self.quality = Some(quality);
    }

    fn read_strange_tool(&mut self) -> Option<()> {
        if self.take("non-craftable") {
            self.item.craftable = false;
        } else {
            self.take("craftable");
        }
        let schema_item = self.find_item()?;
        self.set_item(schema_item.defindex, schema_item.item_quality)
    }

    fn read_wear(&mut self) {
        let wears = [
            "(factory new)",
            "(minimal wear)",
            "(field-tested)",
            "(well-worn)",
            "(battle scarred)",
        ];
        self.item.wear = (1..)
            .zip(wears)
            .find_map(|(id, wear)| self.take(wear).then_some(id));
    }

    fn read_flags(&mut self) {
        if self.take("strange(e)") {
            self.item.quality2 = Some(STRANGE);
            self.is_explicit_elevated_strange = true;
        }
        if self.take("strange") {
            self.quality = Some(STRANGE);
        }
        if self.take("non-craftable") {
            self.item.craftable = false;
        }
        for word in ["untradeable", "untradable", "non-tradeable", "non-tradable"] {
            if self.take(word) {
                self.item.tradable = false;
            }
        }
    }

    fn read_unusualifier(&mut self) -> Option<()> {
        self.set_item(UNUSUALIFIER, UNUSUAL);
        self.name = self.name.replace("unusual ", "");
        self.remove(" unusualifier");
        self.item.target = Some(self.find_item()?.defindex);
        Some(())
    }

    fn read_killstreak(&mut self) {
        let killstreaks = [
            (3, "professional killstreak"),
            (2, "specialized killstreak"),
            (1, "killstreak"),
        ];
        for (level, killstreak) in killstreaks {
            if self.name.contains(killstreak) {
                self.remove(&format!("{killstreak} "));
                self.item.killstreak = level;
                return;
            }
        }
    }

    fn read_australium_and_festive(&mut self) {
        // Australium Gold is a paint
        if !self.name.contains("australium gold") && self.take("australium") {
            self.item.australium = true;
        }
        // Festivized Formation is an effect
        if !self.name.contains("festivized formation") && self.take("festivized") {
            self.item.festive = true;
        }
    }

    fn read_quality(&mut self) {
        let tables = &self.schema.names;
        let known = &tables.names_with_quality;

        let mut search = self.name.clone();
        if let Some(name) = known.iter().find(|name| search.contains(name.as_str())) {
            search = search.replace(name, "").trim().to_string();
            if known.contains(&search) {
                return;
            }
        }

        let found = tables.qualities.iter().find(|(quality, _)| {
            let is_other_name = match quality.as_str() {
                "collector's" => search.contains("chemistry set"),
                "community" => search.starts_with("community sparkle"),
                _ => false,
            };
            search.starts_with(quality) && !is_other_name
        });
        if let Some((quality, id)) = found {
            self.take_first(quality);
            self.set_primary_quality(*id);
        }
    }

    fn read_effect(&mut self) {
        if self.name.contains("chemistry set") || self.is_item_name(&self.name) {
            return;
        }

        let effects = &self.schema.names.effects;
        let is_before_item = |effect: &str| {
            let rest = self.name.strip_prefix(effect);
            rest.is_some_and(|rest| rest.starts_with(' ') && self.is_item_name(rest))
        };
        let exact: Vec<_> = effects
            .iter()
            .filter(|(effect, _)| is_before_item(effect))
            .collect();
        let found = if exact.is_empty() {
            let missing = !letter_bits(&self.name);
            effects
                .iter()
                .zip(&self.schema.names.effect_letters)
                .filter(|(_, letters)| *letters & missing == 0)
                .map(|(effect, _)| effect)
                .find(|(effect, _)| self.name.contains(effect) && self.is_real_effect(effect))
        } else {
            exact
                .into_iter()
                .find(|(effect, _)| self.is_real_effect(effect))
        };
        let Some((effect, id)) = found else {
            return;
        };

        self.take_first(effect);
        self.item.effect = Some(*id);
        // Community Sparkle
        if *id == 4 {
            self.quality = self.quality.or(Some(UNUSUAL));
        } else if self.quality != Some(UNUSUAL) {
            self.set_primary_quality(UNUSUAL);
        }
    }

    fn is_real_effect(&self, effect: &str) -> bool {
        let tables = &self.schema.names;
        let name = self.name.as_str();
        let has_wear = self.item.wear.is_some();

        if has_wear && effect != "hot" && tables.effects_in_paintkits.contains(effect) {
            return false;
        }
        match effect {
            "stardust" => !name.contains("starduster"),
            "showstopper" => name.contains("taunt: ") || name.contains("shred alert"),
            "smoking" => !name.contains("smoking skid lid") || name.starts_with("smoking smoking"),
            "atomic" => !name.contains("subatomic"),
            // Skip Spellbound if item is a Taunt (Spellbound Aspect)
            "spellbound" => !name.contains("taunt:") && !name.contains("shred alert"),
            "accursed" => !name.contains("accursed apparition"),
            "haunted" => !name.contains("haunted kraken"),
            "frostbite" => !name.contains("frostbite bonnet") && !name.contains("frostbite fit"),
            "sizzling" => !name.starts_with("sizzling aroma"),
            // Skip Shotgun, Plaid Potshotter and Shot to Hell
            "hot" => has_wear && name.starts_with("hot "),
            "cool" => has_wear,
            _ => true,
        }
    }

    fn read_paintkit(&mut self) {
        let name = self.name.as_str();
        // Example: Reviver Mk.II, Health and Hell (Green), Chilly Autumn
        let longer_words = ["mk.ii", "(green)", "chilly"];
        let found = self.schema.names.paintkits.iter().find(|(paintkit, _)| {
            name.contains(paintkit)
                && longer_words
                    .iter()
                    .all(|word| !name.contains(word) || paintkit.contains(word))
        });
        let Some((paintkit, id)) = found else {
            return;
        };

        self.name = name
            .replace(paintkit, "")
            .replace('|', "")
            .trim()
            .to_string();
        self.item.paintkit = Some(*id);

        if self.item.effect.is_some() && self.quality == Some(UNUSUAL) {
            match self.item.quality2 {
                Some(STRANGE) if !self.is_explicit_elevated_strange => {
                    self.quality = Some(STRANGE);
                    self.item.quality2 = None;
                }
                Some(STRANGE) | None => self.quality = Some(DECORATED),
                _ => {}
            }
        }
        self.set_default_quality(DECORATED);
    }

    fn find_weapon_skin(&self) -> Option<u32> {
        let paintkit = self.item.paintkit?;
        if self.name.contains("war paint") {
            return None;
        }
        SKIN_PREFABS
            .iter()
            .filter(|(_, weapon)| self.name.contains(weapon))
            .find_map(|(_, weapon)| self.schema.weapon_skin(weapon, paintkit))
    }

    fn read_paint(&mut self) {
        if !self.take("(paint: ") {
            return;
        }
        self.take(")");
        let paints = &self.schema.names.paints;
        self.item.paint = paints
            .iter()
            .find_map(|(paint, color)| self.take(paint).then_some(*color));
    }

    fn read_tool(&mut self) -> Option<()> {
        let killstreak = self.item.killstreak;

        if self.name.contains("kit fabricator") && killstreak != 1 {
            self.defindex = match killstreak {
                2 => Some(20002),
                3 => Some(20003),
                _ => return None,
            };
            self.remove("kit fabricator");
            self.read_target()?;
            self.item.output = Some(KILLSTREAK_KITS[killstreak as usize - 1]);
            self.item.output_quality = Some(UNIQUE);
        }

        if self.name.contains("chemistry set")
            && (self.name.contains("collector's")
                || !self.name.contains("strangifier chemistry set"))
        {
            self.remove("collector's");
            self.remove("chemistry set");
            let is_festive =
                self.name.contains("festive") && !self.name.contains("a rather festive tree");
            self.defindex = Some(if is_festive { 20007 } else { 20006 });
            let schema_item = self.find_item()?;
            self.item.output = Some(schema_item.defindex);
            self.item.output_quality = Some(COLLECTORS);
            self.set_default_quality(schema_item.item_quality);
        }

        if self.take("strangifier chemistry set") {
            self.read_target()?;
            self.set_item(20000, UNIQUE);
            self.item.output = Some(STRANGIFIER);
            self.item.output_quality = Some(UNIQUE);
        }

        if self.take("strangifier") {
            self.defindex = Some(STRANGIFIER);
            self.read_target()?;
        }

        if killstreak > 0 && self.take("kit") {
            self.defindex = Some(KILLSTREAK_KITS[killstreak as usize - 1]);
            let quality = nonzero(self.quality).or(Some(UNIQUE));
            self.read_target()?;
            self.quality = quality;
        }

        Some(())
    }

    fn read_target(&mut self) -> Option<()> {
        if self.name.is_empty() {
            self.set_default_quality(UNIQUE);
        } else {
            let schema_item = self.find_item()?;
            self.item.target = Some(schema_item.defindex);
            self.set_default_quality(schema_item.item_quality);
        }
        Some(())
    }

    fn read_other_item(&mut self) -> Option<()> {
        self.name = self.name.replace(" series ", " ").replace(" series#", " #");
        if self.name.contains("mann co. supply crate #")
            || self.name.contains("mann co. supply munition #")
        {
            return self.read_numbered_crate();
        }

        let mut number = None;
        if let Some((name, text)) = self.name.split_once('#') {
            number = text.trim().parse().ok();
            self.name = name.trim().to_string();
        }

        if let Some(defindex) = retired_key_defindex(&self.name) {
            self.defindex = Some(defindex);
            self.set_default_quality(UNIQUE);
            return Some(());
        }

        let schema_item = self.find_item()?;
        let quality = self.quality.unwrap_or(schema_item.item_quality);
        let mut defindex = schema_item.defindex;
        if quality == GENUINE {
            defindex = exclusive_genuine(defindex).unwrap_or(defindex);
        }

        if schema_item.item_class == "supply_crate" {
            self.item.crateseries = self.schema.crate_series(defindex);
        } else {
            self.item.craftnumber = number;
        }
        self.set_item(defindex, quality)
    }

    fn read_numbered_crate(&mut self) -> Option<()> {
        let name = self.name.as_str();
        let (defindex, series) = if name.contains("select reserve mann co. supply crate #") {
            (5660, 60)
        } else {
            let (crate_name, series) = name.split_once('#')?;
            let series = series.trim().parse().ok()?;
            let defindex = match crate_name {
                "salvaged mann co. supply crate " => SALVAGED_CRATE,
                "mann co. supply crate " => {
                    multi_series_crate(series).filter(|&id| id != SALVAGED_CRATE)?
                }
                "mann co. supply munition " => self.schema.munition_crate(series)?,
                _ => return None,
            };
            (defindex, series)
        };
        self.item.crateseries = Some(series);
        self.set_item(defindex, UNIQUE)
    }
}
