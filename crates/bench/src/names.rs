//! What the points are called from the seat.
//!
//! The Sim names every point one way, with a description on each. A
//! building that has been added to for twenty years isn't like that: each
//! installer named things their own way, and some never typed a
//! description in. Messy names put that on a building: every air handler
//! with its boxes is one installer's work, the rest of the building is
//! another's, and the seed says which of three styles each used.
//!
//! | The Sim's | Camel | Terse |
//! |---|---|---|
//! | `VAV-5-17/ZN-T` | `VAV_5_17/SpaceTemp` | `VAV5-17/RMT` |
//! | `AHU-5/SA-T-SP` | `AHU_5/SaTempSetpt` | `AHU5/SATSP` |
//! | every point described | sensors and outputs described | none described |
//!
//! Only names and descriptions change. A point keeps its type, its units,
//! its states and its place, and every controller keeps its own
//! description, which is where a room's name is to be found. Nothing is
//! named misleadingly.

use bask_points::{ObjectType, PointDb};
use bask_sim::Package;
use bask_sim::package::EquipDef;
use serde::Deserialize;
use std::collections::BTreeSet;

/// How the building's points are named to whoever is in the seat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Naming {
    /// The Sim's own names.
    #[default]
    Tidy,
    /// A style to each installer's work, by the seed.
    Messy,
}

impl Naming {
    pub fn named(text: &str) -> Result<Naming, String> {
        match text {
            "tidy" => Ok(Naming::Tidy),
            "messy" => Ok(Naming::Messy),
            other => Err(format!("names are tidy or messy, not {other:?}")),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Naming::Tidy => "tidy",
            Naming::Messy => "messy",
        }
    }
}

/// One installer's way with names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Tidy,
    Camel,
    Terse,
}

const STYLES: [Style; 3] = [Style::Tidy, Style::Camel, Style::Terse];

impl Style {
    /// A controller's name in this style: `VAV-5-17`, `VAV_5_17`, `VAV5-17`.
    pub fn controller(self, name: &str) -> String {
        match self {
            Style::Tidy => name.to_string(),
            Style::Camel => name.replace('-', "_"),
            Style::Terse => name.replacen('-', "", 1),
        }
    }

    /// A point's name in this style: `ZN-T`, `SpaceTemp`, `RMT`.
    pub fn point(self, name: &str) -> String {
        let parts = name.split('-');
        match self {
            Style::Tidy => name.to_string(),
            Style::Camel => parts
                .map(|p| match p {
                    "ZN" => "Space".to_string(),
                    "T" => "Temp".to_string(),
                    "RH" => "Hum".to_string(),
                    "SP" => "Setpt".to_string(),
                    "C" => "Cmd".to_string(),
                    "S" => "Sts".to_string(),
                    "O" => "Out".to_string(),
                    p => {
                        let mut letters = p.chars();
                        letters
                            .next()
                            .map(|first| first.to_string() + &letters.as_str().to_ascii_lowercase())
                            .unwrap_or_default()
                    }
                })
                .collect(),
            Style::Terse => parts.map(|p| if p == "ZN" { "RM" } else { p }).collect(),
        }
    }

    /// Whether a point of this type has its description typed in.
    pub fn describes(self, kind: ObjectType) -> bool {
        match self {
            Style::Tidy => true,
            Style::Camel => kind.is_input() || kind.is_output(),
            Style::Terse => false,
        }
    }
}

/// Whose work a controller is: an air handler's name for it and its boxes,
/// nothing for the rest of the building.
fn lot<'a>(package: &'a Package, controller: &str) -> Option<&'a str> {
    package
        .equipment
        .iter()
        .find(|e| e.common().id == controller)
        .and_then(|e| match e {
            EquipDef::Ahu(d) => Some(d.common.id.as_str()),
            EquipDef::Vav(d) => Some(d.ahu.as_str()),
            _ => None,
        })
}

/// The style each controller is named in, in the order the building has
/// them. The lots take the three styles in turn from wherever the seed
/// starts, so a building with three lots or more has all three.
pub fn styles(package: &Package, db: &PointDb, seed: u64) -> Vec<Style> {
    // a seed next to another shouldn't start next to it
    let mut x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    let start = ((x ^ (x >> 31)) % STYLES.len() as u64) as usize;
    let mut lots: Vec<Option<&str>> = Vec::new();
    db.devices
        .iter()
        .map(|d| {
            let lot = lot(package, &d.name);
            let at = lots.iter().position(|l| *l == lot).unwrap_or_else(|| {
                lots.push(lot);
                lots.len() - 1
            });
            STYLES[(start + at) % STYLES.len()]
        })
        .collect()
}

/// Renames the building's controllers and the points the seat shows, each
/// controller in its style, and blanks the descriptions that style never
/// had. Fails, changing nothing, if two would end up with one name.
pub fn rename(
    db: &mut PointDb,
    styles: &[Style],
    shown: fn(&bask_points::BacObject) -> bool,
) -> Result<(), String> {
    let mut controllers = BTreeSet::new();
    for (dev, style) in db.devices.iter().zip(styles) {
        if !controllers.insert(style.controller(&dev.name)) {
            return Err(format!(
                "two controllers would both be named {}",
                style.controller(&dev.name)
            ));
        }
        let mut points = BTreeSet::new();
        for o in dev.objects.iter().filter(|o| shown(o)) {
            if !points.insert(style.point(&o.name)) {
                return Err(format!(
                    "{}: two points would both be named {}",
                    dev.name,
                    style.point(&o.name)
                ));
            }
        }
    }
    for (dev, style) in db.devices.iter_mut().zip(styles) {
        dev.name = style.controller(&dev.name);
        for o in dev.objects.iter_mut().filter(|o| shown(o)) {
            o.name = style.point(&o.name);
            if !style.describes(o.object_type) {
                o.description.clear();
            }
        }
    }
    Ok(())
}
