use std::error::Error;
use std::fmt;

use serde::{Deserialize, Serialize};

pub(crate) const STRANGE: u32 = 11;

/// Item object.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub defindex: u32,
    pub quality: u32,
    pub craftable: bool,
    pub tradable: bool,
    /// 0 = none, 1 = basic, 2 = specialized, 3 = professional
    pub killstreak: u32,
    pub australium: bool,
    pub effect: Option<u32>,
    pub festive: bool,
    pub paintkit: Option<u32>,
    /// 1 = Factory New to 5 = Battle Scarred
    pub wear: Option<u32>,
    /// Elevated quality (11 = Strange)
    pub quality2: Option<u32>,
    pub craftnumber: Option<u32>,
    pub crateseries: Option<u32>,
    pub target: Option<u32>,
    pub output: Option<u32>,
    pub output_quality: Option<u32>,
    pub paint: Option<u32>,
}

impl Default for Item {
    fn default() -> Self {
        Self {
            defindex: 0,
            quality: 0,
            craftable: true,
            tradable: true,
            killstreak: 0,
            australium: false,
            effect: None,
            festive: false,
            paintkit: None,
            wear: None,
            quality2: None,
            craftnumber: None,
            crateseries: None,
            target: None,
            output: None,
            output_quality: None,
            paint: None,
        }
    }
}

impl Item {
    /// Converts a SKU to an item object.
    ///
    /// ```
    /// use tf2_utilities::Item;
    ///
    /// let item = Item::from_sku("205;11;kt-3")?;
    /// assert_eq!(item.defindex, 205);
    /// assert_eq!(item.killstreak, 3);
    /// # Ok::<(), tf2_utilities::SkuError>(())
    /// ```
    pub fn from_sku(sku: &str) -> Result<Self, SkuError> {
        let mut parts = sku.split(';');
        let defindex = parts.next().unwrap_or_default();
        let quality = parts.next().ok_or(SkuError::MissingQuality)?;

        let mut item = Self {
            defindex: parse_number(defindex)?.unwrap_or(0),
            quality: parse_number(quality)?.unwrap_or(0),
            ..Self::default()
        };

        for part in parts {
            let attribute = part.replace('-', "");
            match attribute.as_str() {
                "uncraftable" => item.craftable = false,
                "untradable" | "untradeable" => item.tradable = false,
                "australium" => item.australium = true,
                "festive" => item.festive = true,
                "strange" => item.quality2 = Some(STRANGE),
                other => item.set_numbered_attribute(other)?,
            }
        }

        Ok(item)
    }

    /// Converts an item object to a SKU.
    pub fn to_sku(&self) -> String {
        self.build_sku(false)
    }

    /// Converts an item object to a SKU in the legacy order.
    pub fn to_legacy_sku(&self) -> String {
        self.build_sku(true)
    }

    fn set_numbered_attribute(&mut self, attribute: &str) -> Result<(), SkuError> {
        let digits_start = attribute
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(attribute.len());
        let (prefix, digits) = attribute.split_at(digits_start);

        let field = match prefix {
            "u" => &mut self.effect,
            "pk" => &mut self.paintkit,
            "w" => &mut self.wear,
            "td" => &mut self.target,
            "n" => &mut self.craftnumber,
            "c" => &mut self.crateseries,
            "od" => &mut self.output,
            "oq" => &mut self.output_quality,
            "p" => &mut self.paint,
            "kt" => {
                if let Some(killstreak) = parse_number(digits)? {
                    self.killstreak = killstreak;
                }
                return Ok(());
            }
            _ => return Ok(()),
        };

        if let Some(number) = parse_number(digits)? {
            *field = Some(number);
        }
        Ok(())
    }

    fn build_sku(&self, legacy: bool) -> String {
        let mut sku = format!("{};{}", self.defindex, self.quality);

        push_number(&mut sku, "u", self.effect);
        push_flag(&mut sku, "australium", self.australium);
        if !legacy {
            push_number(&mut sku, "n", self.craftnumber);
            push_number(&mut sku, "c", self.crateseries);
        }
        push_flag(&mut sku, "uncraftable", !self.craftable);
        push_flag(&mut sku, "untradable", !self.tradable);
        push_number(&mut sku, "w", self.wear);
        // Red Rock Roscoe is paint kit 0
        if let Some(paintkit) = self.paintkit {
            sku.push_str(&format!(";pk{paintkit}"));
        }
        push_flag(&mut sku, "strange", self.quality2 == Some(STRANGE));
        push_number(&mut sku, "kt-", Some(self.killstreak));
        if legacy {
            push_number(&mut sku, "td-", self.target);
        }
        push_flag(&mut sku, "festive", self.festive);
        if legacy {
            push_number(&mut sku, "n", self.craftnumber);
            push_number(&mut sku, "c", self.crateseries);
        } else {
            push_number(&mut sku, "td-", self.target);
        }
        push_number(&mut sku, "od-", self.output);
        push_number(&mut sku, "oq-", self.output_quality);
        push_number(&mut sku, "p", self.paint);

        sku
    }
}

/// Checks if the SKU is valid or not.
pub fn is_valid_sku(sku: &str) -> bool {
    let sku = sku.strip_suffix('\n').unwrap_or(sku);
    let mut parts = sku.strip_suffix(';').unwrap_or(sku).split(';');
    let (Some(defindex), Some(quality)) = (parts.next(), parts.next()) else {
        return false;
    };
    is_number(defindex) && is_number_up_to(quality, 15) && parts.all(is_valid_attribute)
}

fn is_valid_attribute(attribute: &str) -> bool {
    if matches!(
        attribute,
        "uncraftable" | "untradable" | "untradeable" | "australium" | "festive" | "strange"
    ) {
        return true;
    }
    if let Some(wear) = attribute.strip_prefix('w') {
        return is_number_up_to(wear, 5) && wear != "0";
    }
    if let Some(killstreak) = attribute.strip_prefix("kt-") {
        return is_number_up_to(killstreak, 3);
    }
    if let Some(number) = attribute.strip_prefix('n') {
        return is_number_up_to(number, 100) || (number.len() == 2 && is_number(number));
    }
    ["u", "pk", "p", "td-", "c", "od-", "oq-"]
        .iter()
        .any(|prefix| attribute.strip_prefix(prefix).is_some_and(is_number))
}

pub(crate) fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn is_number_up_to(text: &str, max: u32) -> bool {
    text.parse::<u32>()
        .is_ok_and(|number| number <= max && number.to_string() == text)
}

fn push_flag(sku: &mut String, name: &str, is_set: bool) {
    if is_set {
        sku.push(';');
        sku.push_str(name);
    }
}

fn push_number(sku: &mut String, prefix: &str, number: Option<u32>) {
    if let Some(number) = number.filter(|&n| n != 0) {
        sku.push_str(&format!(";{prefix}{number}"));
    }
}

fn parse_number(text: &str) -> Result<Option<u32>, SkuError> {
    if !is_number(text) {
        return Ok(None);
    }
    match text.parse() {
        Ok(number) => Ok(Some(number)),
        Err(_) => Err(SkuError::NumberTooLarge(text.to_string())),
    }
}

/// Error when a SKU can't be converted.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SkuError {
    MissingQuality,
    NumberTooLarge(String),
}

impl fmt::Display for SkuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingQuality => write!(f, "the SKU has no quality"),
            Self::NumberTooLarge(number) => write!(f, "the number {number} is too large"),
        }
    }
}

impl Error for SkuError {}
