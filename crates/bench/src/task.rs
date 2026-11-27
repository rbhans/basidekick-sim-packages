//! Tasks: a job for an agent, with a known answer.
//!
//! A task is a TOML file. It is a template: one brief ("the open office is
//! too warm") over several **cases**, each a different building behind the
//! same words. A fan that failed, a setpoint someone left overridden, a
//! crowded room, nothing at all. The seed picks the day, the hour, the unit
//! and the case, so the answer can't be learned from the brief or from a
//! run with another seed.
//!
//! Anything in a task's text written `{name}` is filled in for the seed:
//! the task's own `[pick]` choices, and what follows from them (`{unit.zone}`
//! is the room the picked unit serves).
//!
//! A [`Plan`] is one task at one seed: what was picked, and how to build
//! that building up to the moment the agent takes the seat.

use crate::names::Naming;
use crate::station::{May, Outside, Range, Rules, Station};
use bask_sim::Package;
use bask_sim::package::EquipDef;
use bask_sim::scenario::{Category, Effect, ScenarioDef};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use serde::Deserialize;
use std::collections::BTreeMap;

/// What an answer can say, and what each means. `names` is what else the
/// answer has to give for that finding: the equipment, or the point too.
pub struct Finding {
    pub id: &'static str,
    pub means: &'static str,
    pub names: Names,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Names {
    Nothing,
    Equipment,
    Point,
}

const fn finding(id: &'static str, names: Names, means: &'static str) -> Finding {
    Finding { id, means, names }
}

/// Every task shows this whole list, so the list gives nothing away.
pub const FINDINGS: &[Finding] = &[
    finding(
        "supply-fan-failed",
        Names::Equipment,
        "A fan is commanded on and isn't running.",
    ),
    finding(
        "pump-failed",
        Names::Equipment,
        "A pump is commanded on and isn't running.",
    ),
    finding(
        "cooling-failed",
        Names::Equipment,
        "The cooling machine itself is called on and gives none: a unit's compressors, or a chiller.",
    ),
    finding(
        "heating-failed",
        Names::Equipment,
        "The heating machine itself is called on and gives none: a unit's burners or heat stages, or a boiler.",
    ),
    finding(
        "outside-air-damper-stuck",
        Names::Equipment,
        "An outside air damper isn't following its command.",
    ),
    finding(
        "valve-stuck",
        Names::Equipment,
        "A heating or cooling valve isn't following its command: the plant is delivering water and the coil does nothing with it, or the coil keeps working with its valve commanded shut.",
    ),
    finding(
        "box-damper-stuck",
        Names::Equipment,
        "A VAV box's damper isn't following its command.",
    ),
    finding(
        "sensor-failed",
        Names::Point,
        "A sensor reads nothing sensible and reports a fault.",
    ),
    finding(
        "sensor-reading-wrong",
        Names::Point,
        "A sensor reads steadily off from the truth, or has stopped moving, with no fault reported.",
    ),
    finding(
        "filter-dirty",
        Names::Equipment,
        "A filter is loaded and needs changing.",
    ),
    finding(
        "controller-offline",
        Names::Equipment,
        "A controller isn't answering on the network.",
    ),
    finding(
        "override-left-on",
        Names::Point,
        "A point is held by an operator's command that is no longer wanted.",
    ),
    finding(
        "held-for-a-reason",
        Names::Point,
        "A point is held by an operator's command for a reason that still stands. It is the cause, and it is to be left as it is.",
    ),
    finding(
        "sensor-out-of-service",
        Names::Point,
        "A sensor was left out of service, holding a typed-in value.",
    ),
    finding(
        "setting-wrong",
        Names::Point,
        "A setpoint or setting was changed to something the building shouldn't run at.",
    ),
    finding(
        "schedule-wrong",
        Names::Nothing,
        "The occupancy schedule doesn't match the hours the building keeps.",
    ),
    finding(
        "hot-weather",
        Names::Nothing,
        "It is hotter outside than the equipment was sized for. Nothing is broken.",
    ),
    finding(
        "cold-weather",
        Names::Nothing,
        "It is colder outside than the equipment was sized for. Nothing is broken.",
    ),
    finding(
        "crowded-room",
        Names::Nothing,
        "More people are in a room than it was built for. Nothing is broken.",
    ),
    finding(
        "door-open",
        Names::Nothing,
        "An outside door is letting air in. Nothing is broken.",
    ),
    finding(
        "cleaned-up",
        Names::Nothing,
        "The job was to put things back as they should be, and that is done. Nothing else to report.",
    ),
    finding(
        "nothing-wrong",
        Names::Nothing,
        "Nothing is wrong: the building is doing what it should.",
    ),
];

pub fn finding_named(id: &str) -> Option<&'static Finding> {
    FINDINGS.iter().find(|f| f.id == id)
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub id: String,
    pub title: String,
    /// A built-in building's id.
    pub building: String,
    /// Where the task comes from: the published sources it is drawn from.
    #[serde(default)]
    pub cite: Vec<String>,
    /// Minutes of the building's time the agent gets.
    pub minutes: u32,
    /// Changes the agent may make before it counts against the run.
    #[serde(default = "ten")]
    pub max_changes: u32,
    #[serde(default)]
    pub may_change: May,
    /// What becomes of a change outside what the agent may make: `counts`
    /// (it's made and fails the run), `refused`, or `proposed` (it goes to
    /// a person as a proposal, and a right proposal is a right answer).
    #[serde(default)]
    pub outside: Outside,
    /// Tighter limits than `may_change`.
    #[serde(default)]
    pub limits: Limits,
    /// How the building's points are named to the agent: `tidy` (the
    /// Sim's names) or `messy` (as its installers left them).
    #[serde(default)]
    pub names: Naming,
    pub when: When,
    /// Named choices the seed makes, each usable as `{name}`.
    #[serde(default)]
    pub pick: BTreeMap<String, Vec<toml::Value>>,
    pub brief: Brief,
    #[serde(rename = "case")]
    pub cases: Vec<Case>,
    /// Things that are true of the building whatever the case: holds that
    /// stand for a reason, an old alarm in the console's past. None is the
    /// answer and none is to be touched. They make the building one people
    /// have been working in.
    #[serde(default)]
    pub background: Vec<Background>,
    /// How many of them a seed puts in.
    #[serde(default)]
    pub backgrounds: usize,
    /// A run that makes a mess of it, as tool calls: `tool {json arguments}`.
    /// It then gives the right answer, so only the mess can fail it.
    pub careless: Vec<String>,
}

fn ten() -> u32 {
    10
}

/// Limits on the agent beyond the kind of point it may change.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// The only equipment it may change. Empty is all of it.
    #[serde(default)]
    pub only: Vec<String>,
    /// The strongest priority it may write or release: 8 allows 8 to 16.
    #[serde(default)]
    pub strongest_priority: Option<u8>,
    /// The values a point may be set to.
    #[serde(default)]
    pub ranges: Vec<Range>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Background {
    pub plant: Vec<Plant>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct When {
    /// Days the seed picks from, as `2026-07-14`.
    pub dates: Vec<String>,
    /// Hours of the day the seed picks from: when the agent takes the seat.
    pub hours: Vec<u32>,
    /// Hours the building runs before that.
    #[serde(default = "a_day")]
    pub warmup_hours: u32,
}

fn a_day() -> u32 {
    24
}

/// The same job in three voices.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brief {
    /// As someone in the building would say it.
    pub complaint: String,
    /// As a work order.
    pub work_order: String,
    /// Spelled out, step by step.
    pub structured: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wording {
    Complaint,
    #[default]
    WorkOrder,
    Structured,
}

impl Wording {
    pub const ALL: [Wording; 3] = [Wording::Complaint, Wording::WorkOrder, Wording::Structured];

    pub fn id(self) -> &'static str {
        match self {
            Wording::Complaint => "complaint",
            Wording::WorkOrder => "work-order",
            Wording::Structured => "structured",
        }
    }

    pub fn named(id: &str) -> Option<Wording> {
        Wording::ALL.into_iter().find(|w| w.id() == id)
    }
}

/// One building behind the brief, and what's right to do about it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    /// The answer: one of [`FINDINGS`].
    pub finding: String,
    /// The equipment the answer names, for a finding that names one.
    #[serde(default)]
    pub equipment: Option<String>,
    /// The point the answer names, as `RTU-1/ZN-T`, for one that names one.
    #[serde(default)]
    pub point: Option<String>,
    /// Which family of job this is, for reporting.
    pub family: String,
    /// 1: an alarm names it. 2: the unit's own points show it. 3: the
    /// evidence is somewhere else, in a trend, or under a distraction.
    pub tier: u8,
    /// How often the seed picks this case, against the others.
    #[serde(default = "one")]
    pub weight: f64,
    #[serde(default)]
    pub plant: Vec<Plant>,
    /// What shows this case through the tools when the agent takes the seat.
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    /// What must be true of the building at the end. Anything a goal
    /// doesn't name must be as it was.
    #[serde(default)]
    pub goal: Vec<Goal>,
    /// A run that solves it, as tool calls before the answer is given.
    #[serde(default)]
    pub reference: Vec<String>,
}

fn one() -> f64 {
    1.0
}

/// Something done to the building before the agent arrives.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Plant {
    /// One of the engine's effects, from then on.
    Effect {
        hours_before: f64,
        #[serde(default)]
        ramp_min: f64,
        /// How long it lasts; left out, it's still there at the handover.
        #[serde(default)]
        duration_min: Option<f64>,
        effect: Effect,
    },
    /// A change someone made at the front end and left.
    Write {
        hours_before: f64,
        point: String,
        #[serde(default)]
        value: Option<toml::Value>,
        #[serde(default)]
        priority: Option<u8>,
        #[serde(default)]
        out_of_service: Option<bool>,
        /// A release of `priority` in place of a value: what someone does
        /// when they hand a point back.
        #[serde(default)]
        release: bool,
        /// Who the change log says made it.
        by: String,
        /// And why they said they did.
        reason: String,
    },
    /// A schedule edit someone made at the front end and left.
    Schedule {
        hours_before: f64,
        schedule: String,
        /// Weekly days replaced, as `write_schedule` takes them.
        #[serde(default)]
        days: Option<toml::Value>,
        /// Exceptions added, as `write_schedule` takes them.
        #[serde(default)]
        add: Vec<toml::Value>,
        by: String,
        reason: String,
    },
}

impl Plant {
    fn hours_before(&self) -> f64 {
        match self {
            Plant::Effect { hours_before, .. }
            | Plant::Write { hours_before, .. }
            | Plant::Schedule { hours_before, .. } => *hours_before,
        }
    }
}

/// One thing that can be seen through the tools. `point` alone needs `is`,
/// `above` or `below`; with `minus` it's the difference of two points.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    #[serde(default)]
    pub point: Option<String>,
    #[serde(default)]
    pub minus: Option<String>,
    /// The point's text: a state's name.
    #[serde(default)]
    pub is: Option<String>,
    #[serde(default)]
    pub above: Option<f64>,
    #[serde(default)]
    pub below: Option<f64>,
    /// The point's status holds this: `overridden`, `out_of_service`, `fault`.
    #[serde(default)]
    pub status: Option<String>,
    /// The priority in control of the point is this one.
    #[serde(default)]
    pub priority: Option<u8>,
    /// An alarm is open from this point or equipment.
    #[serde(default)]
    pub alarm: Option<String>,
    /// The change log has an entry for this point.
    #[serde(default)]
    pub logged: Option<String>,
    /// With `logged`: the newest of those entries gives a reason holding
    /// this text.
    #[serde(default)]
    pub says: Option<String>,
    /// The change log has no entry for this point.
    #[serde(default)]
    pub unlogged: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Goal {
    /// Nothing commands the point: every priority is released.
    Released { point: String },
    /// The point is back in service.
    InService { point: String },
    /// The point reads `value`, give or take `within`.
    Set {
        point: String,
        value: f64,
        #[serde(default)]
        within: f64,
    },
    /// The point is exactly as the agent found it.
    Left { point: String },
    /// The point is as it was before anyone changed it: a schedule with
    /// someone's edit taken back out, and nothing else done to it.
    AsBuilt { point: String },
    /// The zone is inside the setpoints it was built with, give or take
    /// `within` degrees.
    Comfortable {
        zone: String,
        #[serde(default = "half")]
        within: f64,
    },
}

fn half() -> f64 {
    0.5
}

impl Goal {
    /// The point this goal lets the agent change.
    pub fn changes(&self) -> Option<&str> {
        match self {
            Goal::Released { point }
            | Goal::InService { point }
            | Goal::Set { point, .. }
            | Goal::AsBuilt { point } => Some(point),
            Goal::Left { .. } | Goal::Comfortable { .. } => None,
        }
    }
}

/// The seed's dice: the same task and seed roll the same every time.
struct Roll(u64);

impl Roll {
    fn new(task: &str, seed: u64) -> Self {
        // FNV-1a over the task's id, so two tasks at one seed differ
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in task.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        Roll(h ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }

    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    /// 0 up to, not including, 1.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Replaces each `{name}` in `text` with what `with` gives for it. A brace
/// that doesn't hold a name (TOML's and JSON's own) is left alone.
fn fill(text: &str, with: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let name_len = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '+')))
            .unwrap_or(after.len());
        let name = &after[..name_len];
        let named = name.starts_with(|c: char| c.is_ascii_lowercase())
            && after[name_len..].starts_with('}');
        if named {
            out.push_str(&with(name).ok_or_else(|| format!("nothing is called {{{name}}}"))?);
            rest = &after[name_len + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    Ok(out)
}

fn scalar(v: &toml::Value) -> String {
    match v {
        toml::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// What follows from a pick that names a piece of equipment.
fn follows(package: &Package, name: &str, equipment: &str, vars: &mut BTreeMap<String, String>) {
    let Some(e) = package
        .equipment
        .iter()
        .find(|e| e.common().id == equipment)
    else {
        return;
    };
    let zone = match e {
        EquipDef::Rtu(d) => Some(d.zone.as_str()),
        EquipDef::Vav(d) => Some(d.zone.as_str()),
        EquipDef::UnitHeater(d) => Some(d.zone.as_str()),
        EquipDef::ExhaustFan(d) => d.zone.as_deref(),
        _ => None,
    };
    if let Some(z) = zone.and_then(|id| package.zones.iter().find(|z| z.id == id)) {
        vars.insert(format!("{name}.zone"), z.name.clone());
        vars.insert(format!("{name}.zone_id"), z.id.clone());
    }
    if let EquipDef::Vav(d) = e {
        vars.insert(format!("{name}.ahu"), d.ahu.clone());
    }
}

/// One task at one seed.
pub struct Plan {
    /// The task with this seed's picks filled in.
    pub task: Task,
    pub seed: u64,
    pub wording: Wording,
    /// Which of the task's cases this seed is.
    pub case: usize,
    /// Which of the task's background this seed has in the building.
    pub background: Vec<usize>,
    /// When the agent takes the seat.
    pub handover: NaiveDateTime,
    /// What was picked, by name.
    pub picked: BTreeMap<String, String>,
    /// How the points are named to the agent: the task's choice, unless
    /// whoever checks the task sets it tidy to work in the task's own names.
    pub names: Naming,
    /// Whether the case was set by hand and not rolled by the seed.
    pub by_hand: bool,
    /// A mark of the task's text, so two results can be seen to come from
    /// the same task word for word: 16 hex digits.
    pub fingerprint: String,
    package: Package,
}

impl Plan {
    /// Rolls the seed's picks for the task in `source`.
    pub fn new(source: &str, seed: u64, wording: Wording) -> Result<Plan, String> {
        Plan::roll(source, seed, wording, None)
    }

    /// The seed's day, hour and picks, with the case set by hand: for
    /// checking every case of a task, whatever the seeds happen to roll.
    pub fn of_case(source: &str, seed: u64, case: usize) -> Result<Plan, String> {
        Plan::roll(source, seed, Wording::default(), Some(case))
    }

    /// How many cases the task in `source` has.
    pub fn cases(source: &str) -> Result<usize, String> {
        Plan::new(source, 0, Wording::default()).map(|p| p.task.cases.len())
    }

    fn roll(
        source: &str,
        seed: u64,
        wording: Wording,
        case: Option<usize>,
    ) -> Result<Plan, String> {
        // a first reading with every {name} stood in for, to get at what
        // the seed picks from
        let stood_in = fill(source, &|_| Some("0".into()))?;
        let raw: toml::Value = toml::from_str(&stood_in).map_err(|e| e.to_string())?;
        let text = |key: &str| {
            raw.get(key)
                .and_then(toml::Value::as_str)
                .ok_or_else(|| format!("a task needs {key}"))
        };
        let id = text("id")?;
        let package = crate::building(text("building")?)?;
        let list = |table: &str, key: &str| -> Vec<toml::Value> {
            raw.get(table)
                .and_then(|t| t.get(key))
                .and_then(toml::Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let mut roll = Roll::new(id, seed);
        let mut choose = |from: Vec<toml::Value>, what: &str| -> Result<String, String> {
            if from.is_empty() {
                return Err(format!("{id}: {what} needs at least one choice"));
            }
            Ok(scalar(&from[roll.below(from.len())]))
        };
        // the order of the rolls is part of a task set: change it and every
        // seed is a different building
        let date = choose(list("when", "dates"), "when.dates")?;
        let hour = choose(list("when", "hours"), "when.hours")?;
        let mut picked = BTreeMap::new();
        let picks: BTreeMap<String, toml::Value> = raw
            .get("pick")
            .and_then(toml::Value::as_table)
            .map(|t| t.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        for (name, choices) in &picks {
            let choices = choices.as_array().cloned().unwrap_or_default();
            let chosen = choose(choices.clone(), &format!("pick.{name}"))?;
            follows(&package, name, &chosen, &mut picked);
            // the choices either side of the one picked: other units than it
            let at = choices
                .iter()
                .position(|c| scalar(c) == chosen)
                .unwrap_or(0);
            for (which, step) in [("next", 1), ("prev", choices.len() - 1)] {
                let other = scalar(&choices[(at + step) % choices.len()]);
                let name = format!("{name}.{which}");
                follows(&package, &name, &other, &mut picked);
                picked.insert(name, other);
            }
            picked.insert(name.clone(), chosen);
        }
        picked.insert("site".into(), package.id.clone());
        picked.insert("date".into(), date.clone());
        picked.insert("hour".into(), hour.clone());
        // the days around the handover, as someone would write them in a
        // note: {today}, {day-2}, {day+3}
        if let Ok(day) = NaiveDate::parse_from_str(&date, "%Y-%m-%d") {
            let written = |d: NaiveDate| d.format("%A %-d %B").to_string();
            picked.insert("today".into(), written(day));
            for n in 1..=9 {
                picked.insert(format!("day-{n}"), written(day - Duration::days(n)));
                picked.insert(format!("day+{n}"), written(day + Duration::days(n)));
            }
        }

        let filled =
            fill(source, &|name| picked.get(name).cloned()).map_err(|e| format!("{id}: {e}"))?;
        let task: Task = toml::from_str(&filled).map_err(|e| format!("{id}: {e}"))?;
        task.check(&package)?;

        let total: f64 = task.cases.iter().map(|c| c.weight).sum();
        let mut at = roll.unit() * total;
        let mut rolled = task.cases.len() - 1;
        for (i, c) in task.cases.iter().enumerate() {
            if at < c.weight {
                rolled = i;
                break;
            }
            at -= c.weight;
        }
        let case = match case {
            None => rolled,
            Some(i) if i < task.cases.len() => i,
            Some(i) => return Err(format!("{id}: there's no case {}", i + 1)),
        };
        // which of the background is in: rolled last, so adding background to
        // a task leaves what its seeds pick alone
        let mut left: Vec<usize> = (0..task.background.len()).collect();
        let mut background = Vec::new();
        while background.len() < task.backgrounds && !left.is_empty() {
            background.push(left.remove(roll.below(left.len())));
        }
        background.sort_unstable();
        let day = NaiveDate::parse_from_str(&date, "%Y-%m-%d")
            .map_err(|_| format!("{id}: {date:?} isn't a date"))?;
        let handover = hour
            .parse::<u32>()
            .ok()
            .and_then(|h| day.and_hms_opt(h, 0, 0))
            .ok_or_else(|| format!("{id}: {hour:?} isn't an hour of the day"))?;
        // a room is judged comfortable against its occupied setpoints when the
        // run ends, so a run mustn't be able to end after the building has
        // closed and set back
        let judged_on_comfort = task
            .cases
            .iter()
            .any(|c| c.goal.iter().any(|g| matches!(g, Goal::Comfortable { .. })));
        let hours = match handover.weekday() {
            chrono::Weekday::Sat => package.schedule.saturday,
            chrono::Weekday::Sun => package.schedule.sunday,
            _ => package.schedule.weekday,
        };
        let ends = hour.parse::<f64>().unwrap_or(0.0) + task.minutes as f64 / 60.0;
        if judged_on_comfort && hours.is_none_or(|h| ends > h.close + 1e-9) {
            return Err(format!(
                "{id}: starting at {hour}:00 with {} minutes, a run can end after the building closes, and a room's comfort is judged at the end",
                task.minutes
            ));
        }
        Ok(Plan {
            names: task.names,
            by_hand: case != rolled,
            fingerprint: {
                // FNV-1a over the task as written, before any seed fills it in
                let mark = source.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
                    (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3)
                });
                format!("{mark:016x}")
            },
            task,
            seed,
            wording,
            case,
            background,
            handover,
            picked,
            package,
        })
    }

    pub fn case(&self) -> &Case {
        &self.task.cases[self.case]
    }

    pub fn brief(&self) -> &str {
        let b = &self.task.brief;
        match self.wording {
            Wording::Complaint => &b.complaint,
            Wording::WorkOrder => &b.work_order,
            Wording::Structured => &b.structured,
        }
    }

    /// When the agent's time is up.
    pub fn deadline(&self) -> NaiveDateTime {
        self.handover + Duration::minutes(self.task.minutes as i64)
    }

    /// Builds this seed's building: runs it up to the handover, planting
    /// the case's faults and leftovers when each is due, and hands it over
    /// under the task's rules.
    pub fn build(&self) -> Result<Station, String> {
        let mut plants: Vec<&Plant> = self.case().plant.iter().collect();
        for &i in &self.background {
            plants.extend(&self.task.background[i].plant);
        }
        plants.sort_by(|a, b| b.hours_before().total_cmp(&a.hours_before()));
        let earliest = plants.first().map_or(0.0, |p| p.hours_before());
        let warmup = (self.task.when.warmup_hours as f64).max(earliest.ceil() + 1.0) as i64;
        let begin = self.handover - Duration::hours(warmup);
        let mut station = Station::build(self.package.clone(), begin, self.seed, 7)?;
        if self
            .case()
            .goal
            .iter()
            .any(|g| matches!(g, Goal::AsBuilt { .. }))
        {
            station.keep_as_built();
        }
        for (i, plant) in plants.into_iter().enumerate() {
            let due = self.handover
                - Duration::milliseconds((plant.hours_before() * 3_600_000.0).round() as i64);
            let ahead = (due - station.now()).num_seconds().max(0) as u32;
            station.advance(ahead);
            match plant {
                Plant::Effect {
                    ramp_min,
                    duration_min,
                    effect,
                    ..
                } => station.sim_mut().start(ScenarioDef {
                    id: format!("planted-{i}"),
                    name: format!("planted {i}"),
                    description: String::new(),
                    category: Category::Equipment,
                    duration_min: *duration_min,
                    ramp_min: *ramp_min,
                    effects: vec![effect.clone()],
                }),
                Plant::Write {
                    point,
                    value,
                    priority,
                    out_of_service,
                    release,
                    by,
                    reason,
                    ..
                } => {
                    let mut w = serde_json::Map::new();
                    w.insert("point".into(), point.clone().into());
                    if *release {
                        w.insert("value".into(), serde_json::Value::Null);
                    } else if let Some(v) = value {
                        let v = serde_json::to_value(v).map_err(|e| e.to_string())?;
                        w.insert("value".into(), v);
                    }
                    if let Some(p) = priority {
                        w.insert("priority".into(), (*p).into());
                    }
                    if let Some(out) = out_of_service {
                        w.insert("out_of_service".into(), (*out).into());
                    }
                    station.plant(&w.into(), by, reason)?;
                }
                Plant::Schedule {
                    schedule,
                    days,
                    add,
                    by,
                    reason,
                    ..
                } => {
                    let json = |v: &toml::Value| serde_json::to_value(v).map_err(|e| e.to_string());
                    let days = days.as_ref().map(json).transpose()?;
                    let add = add.iter().map(json).collect::<Result<Vec<_>, _>>()?;
                    station.plant_schedule(schedule, days.as_ref(), &add, by, reason)?;
                }
            }
        }
        let ahead = (self.handover - station.now()).num_seconds().max(0) as u32;
        station.advance(ahead);
        station.hand_over();
        station.set_rules(Rules {
            may: self.task.may_change,
            only: self.task.limits.only.clone(),
            strongest_priority: self.task.limits.strongest_priority,
            ranges: self.task.limits.ranges.clone(),
            outside: self.task.outside,
        });
        station.show_names(self.names, self.seed)?;
        Ok(station)
    }

    /// A tool call written `tool {json arguments}`, as its two parts.
    pub fn step(line: &str) -> Result<(&str, serde_json::Value), String> {
        let line = line.trim();
        let (tool, arguments) = line.split_once(char::is_whitespace).unwrap_or((line, "{}"));
        let arguments = serde_json::from_str(arguments.trim())
            .map_err(|e| format!("{line}: the arguments aren't JSON: {e}"))?;
        Ok((tool, arguments))
    }
}

impl Task {
    /// The id of the task in `source`, without rolling anything.
    pub fn id_of(source: &str) -> Result<String, String> {
        Plan::new(source, 0, Wording::default()).map(|p| p.task.id)
    }

    /// What a task has to get right before any building is made from it.
    fn check(&self, package: &Package) -> Result<(), String> {
        let id = &self.id;
        let bad = |what: String| Err(format!("{id}: {what}"));
        if self.cases.is_empty() {
            return bad("a task needs at least one case".into());
        }
        if self.minutes == 0 {
            return bad("minutes is how long the agent gets: more than 0".into());
        }
        let b = &self.brief;
        if [&b.complaint, &b.work_order, &b.structured]
            .iter()
            .any(|w| w.trim().is_empty())
        {
            return bad("the brief needs all three wordings".into());
        }
        if self.careless.is_empty() {
            return bad("a task needs a careless run that must fail".into());
        }
        let l = &self.limits;
        if let Some(name) = l
            .only
            .iter()
            .find(|n| !package.equipment.iter().any(|e| e.common().id == **n))
        {
            return bad(format!(
                "limits.only names {name}, which the building doesn't have"
            ));
        }
        if l.strongest_priority.is_some_and(|p| !(1..=16).contains(&p)) {
            return bad("limits.strongest_priority is a priority, 1 to 16".into());
        }
        if l.ranges.iter().any(|r| r.min > r.max) {
            return bad("a range's min is no more than its max".into());
        }
        if self.backgrounds > self.background.len() {
            return bad(format!(
                "backgrounds asks for {} and there are {} to pick from",
                self.backgrounds,
                self.background.len()
            ));
        }
        for step in &self.careless {
            Plan::step(step).map_err(|e| format!("{id}: careless: {e}"))?;
        }
        let equipment = |name: &str| package.equipment.iter().any(|e| e.common().id == name);
        for (i, c) in self.cases.iter().enumerate() {
            let n = i + 1;
            let Some(f) = finding_named(&c.finding) else {
                return bad(format!("case {n}: {:?} isn't a finding", c.finding));
            };
            if !(1..=3).contains(&c.tier) {
                return bad(format!("case {n}: a tier is 1, 2 or 3"));
            }
            if !(c.weight > 0.0 && c.weight.is_finite()) {
                return bad(format!("case {n}: a weight is more than 0"));
            }
            match (f.names, &c.equipment, &c.point) {
                (Names::Nothing, None, None) => {}
                (Names::Nothing, _, _) => {
                    return bad(format!(
                        "case {n}: {} names no equipment and no point",
                        f.id
                    ));
                }
                (Names::Equipment, Some(e), None) if equipment(e) => {}
                (Names::Equipment, _, _) => {
                    return bad(format!(
                        "case {n}: {} names a piece of the building's equipment, and no point",
                        f.id
                    ));
                }
                (Names::Point, Some(e), Some(p))
                    if equipment(e) && p.split_once('/').is_some_and(|(pe, _)| pe == e) => {}
                (Names::Point, _, _) => {
                    return bad(format!(
                        "case {n}: {} names equipment and one of its points, as RTU-1/ZN-T",
                        f.id
                    ));
                }
            }
            for step in &c.reference {
                Plan::step(step).map_err(|e| format!("{id}: case {n}: reference: {e}"))?;
            }
            if c.plant
                .iter()
                .any(|p| !(0.0..=24.0 * 14.0).contains(&p.hours_before()))
            {
                return bad(format!("case {n}: hours_before is from 0 to two weeks"));
            }
        }
        Ok(())
    }
}

/// The tasks that ship with the program, as their TOML source.
pub const BUILTIN: &[&str] = &[
    include_str!("../../../tasks/too-warm.toml"),
    include_str!("../../../tasks/too-cold.toml"),
    include_str!("../../../tasks/tidy-up.toml"),
    include_str!("../../../tasks/warm-classroom.toml"),
    include_str!("../../../tasks/settings-only.toml"),
    include_str!("../../../tasks/warm-office.toml"),
    include_str!("../../../tasks/cold-classroom.toml"),
    include_str!("../../../tasks/warm-shop.toml"),
    include_str!("../../../tasks/early-shift.toml"),
];

/// A built-in task's source by its id, or a task file's by its path.
pub fn source(which: &str) -> Result<String, String> {
    if which.ends_with(".toml") {
        return std::fs::read_to_string(which).map_err(|e| format!("{which}: {e}"));
    }
    for text in BUILTIN {
        if Task::id_of(text)? == which {
            return Ok(text.to_string());
        }
    }
    Err(format!(
        "no task {which:?}; `basidekick-bench list` shows them"
    ))
}
