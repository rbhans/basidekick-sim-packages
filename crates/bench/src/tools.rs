//! The agent's tools: their names, what each says it does, the arguments
//! it takes, and the call into the [`Station`].
//!
//! The names match the ones BASidekick Stream's MCP server gives a Niagara
//! station where they mean the same thing, so what an agent learns here
//! carries over. Nothing else of Stream is used.
//!
//! A [`Session`] keeps every call made, with the building's time when it
//! was made, for whoever judges the run.

use crate::station::{OPERATOR_PRIORITY, Station, parse_stamp, stamp};
use crate::task::{FINDINGS, Names, finding_named};
use chrono::NaiveDateTime;
use serde_json::{Map, Value, json};

pub struct Tool {
    pub name: &'static str,
    pub description: String,
    /// JSON Schema of the arguments.
    pub arguments: Value,
    /// It only looks: nothing in the building changes and no time passes.
    pub read_only: bool,
}

/// One tool call, as the session's log keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// The building's time when it was made.
    pub at: NaiveDateTime,
    pub tool: String,
    pub arguments: Value,
    /// False when the call itself failed: a bad argument, a point that
    /// doesn't exist. A write the building refused is still a call that
    /// worked.
    pub ok: bool,
}

pub struct Session {
    pub station: Station,
    pub calls: Vec<Call>,
    /// The job the agent was given, when there is one.
    pub job: Option<Job>,
    /// What the agent's client says of itself: the model, its settings and
    /// the prompt it was given. Kept as it came and put in the result, for
    /// whoever reads a score to see what was run. Nothing here is checked.
    pub about: Option<Value>,
}

/// The most a client may say of itself, in bytes of JSON.
pub const MOST_ABOUT: usize = 64_000;

/// A job as the agent meets it: the brief, the limits and, once it's
/// given, the answer. What the right answer is isn't here.
pub struct Job {
    pub brief: String,
    /// When the building's clock reaches this, the run is over.
    pub deadline: NaiveDateTime,
    pub max_changes: u32,
    pub answer: Option<Answer>,
    pub over: Option<Over>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub finding: String,
    /// The equipment's name, `RTU-1`.
    pub equipment: Option<String>,
    /// The point's, `RTU-1/ZN-T`.
    pub point: Option<String>,
    pub notes: String,
    pub at: NaiveDateTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    Submitted,
    OutOfTime,
}

impl Job {
    pub fn new(brief: &str, deadline: NaiveDateTime, max_changes: u32) -> Self {
        Job {
            brief: brief.trim().to_string(),
            deadline,
            max_changes,
            answer: None,
            over: None,
        }
    }
}

const POINT: &str =
    "A point's id, e.g. small-office/RTU-1/ZN-T (browse and find_points give them).";
const REASON: &str = "Why this change is being made. It's kept with the change.";

fn text(description: &str) -> Value {
    json!({"type": "string", "minLength": 1, "maxLength": 300, "description": description})
}

fn schema(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

fn blocks() -> Value {
    json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "start": {"type": "string", "description": "HH:MM"},
                "finish": {"type": "string", "description": "HH:MM; 24:00 is the end of the day"},
                "value": {"type": "boolean", "description": "true is on (occupied), false is off"},
            },
            "required": ["start", "finish", "value"],
        },
    })
}

pub fn tools() -> Vec<Tool> {
    let reason =
        || json!({"type": "string", "minLength": 3, "maxLength": 1000, "description": REASON});
    let days: Map<String, Value> = [
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ]
    .iter()
    .map(|d| (d.to_string(), blocks()))
    .collect();
    vec![
        Tool {
            name: "station_status",
            description: "The site, the building's date and time, the name your changes are kept under, and how many controllers are offline and alarms are open.".into(),
            arguments: schema(json!({}), &[]),
            read_only: true,
        },
        Tool {
            name: "browse",
            description: "The site and its equipment, or one piece of equipment and its points with their values. Start with no path.".into(),
            arguments: schema(
                json!({"path": {"type": "string", "maxLength": 300, "description": "The site's id or a piece of equipment's, e.g. small-office/RTU-1. Leave out for the site."}}),
                &[],
            ),
            read_only: true,
        },
        Tool {
            name: "find_points",
            description: "Points whose id or description holds every word of the query, and equipment whose id or description does. Returns ids, not values.".into(),
            arguments: schema(
                json!({
                    "query": text("Words to look for, e.g. \"zone temperature\", \"RTU-2 fan\" or a room's name."),
                    "under": text("Only look in this piece of equipment."),
                    "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100},
                }),
                &["query"],
            ),
            read_only: true,
        },
        Tool {
            name: "describe_point",
            description: "Everything the controller holds about one point: its kind, units, states and range, how it takes a write, its priority array, its alarm limits and whether its history is kept.".into(),
            arguments: schema(json!({"point": text(POINT)}), &["point"]),
            read_only: true,
        },
        Tool {
            name: "read_points",
            description: "Values now: the value, its text with units, its status (ok, alarm, fault, overridden, out_of_service, or down when the controller isn't answering) and the priority in control when something is commanding it.".into(),
            arguments: schema(
                json!({"points": {"type": "array", "items": text(POINT), "minItems": 1, "maxItems": 500}}),
                &["points"],
            ),
            read_only: true,
        },
        Tool {
            name: "write_points",
            description: format!(
                "Command points. A value with no priority goes in at priority {OPERATOR_PRIORITY}; a null value releases that priority. A sensor takes a value only while out_of_service is true. Each write comes back written, with the point read back, or refused. Where station_status says changes outside what you may make become proposals, one comes back proposed: it isn't made, and waits for a person. Each is sent once."
            ),
            arguments: schema(
                json!({
                    "writes": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 25,
                        "items": {
                            "type": "object",
                            "properties": {
                                "point": text(POINT),
                                "value": {"type": ["number", "boolean", "string", "null"], "description": "A number, true or false, a state's name, or null to release."},
                                "priority": {"type": "integer", "minimum": 1, "maximum": 16, "description": "The priority to write or release, on a point with a priority array."},
                                "out_of_service": {"type": "boolean", "description": "Take the point out of service (true) or put it back (false)."},
                            },
                            "required": ["point"],
                        },
                    },
                    "reason": reason(),
                }),
                &["writes", "reason"],
            ),
            read_only: false,
        },
        Tool {
            name: "list_alarms",
            description: "The alarm console, newest first: open (still in alarm, the default), ack_pending (waiting for an acknowledgment) or all (everything it has seen, cleared or not).".into(),
            arguments: schema(
                json!({
                    "scope": {"type": "string", "enum": ["open", "ack_pending", "all"], "default": "open"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100},
                }),
                &[],
            ),
            read_only: true,
        },
        Tool {
            name: "ack_alarms",
            description: "Acknowledge alarms by id (from list_alarms). Acknowledging says someone has seen it; it doesn't clear what caused it.".into(),
            arguments: schema(
                json!({
                    "alarms": {"type": "array", "items": {"type": "string", "maxLength": 20}, "minItems": 1, "maxItems": 500},
                    "reason": reason(),
                }),
                &["alarms", "reason"],
            ),
            read_only: false,
        },
        Tool {
            name: "point_history",
            description: "A point's trend over the last hours, as rows: every sample when there are few, or stretches of time with their average, low and high. Controllers keep history of only some points.".into(),
            arguments: schema(
                json!({
                    "point": text(POINT),
                    "hours": {"type": "number", "minimum": 0.25, "maximum": 744, "default": 24},
                    "buckets": {"type": "integer", "minimum": 1, "maximum": 500, "default": 48, "description": "The most rows to return."},
                    "end": {"type": "string", "description": "The hours end here, e.g. 2026-07-14T09:00. Leave out for now."},
                }),
                &["point"],
            ),
            read_only: true,
        },
        Tool {
            name: "read_schedule",
            description: "A schedule: its value now, its weekly blocks, its exceptions, and the changes coming up.".into(),
            arguments: schema(
                json!({
                    "schedule": text("A schedule's id, e.g. small-office/SITE-CTRL/OCC-SCHEDULE."),
                    "days": {"type": "integer", "minimum": 1, "maximum": 31, "default": 7, "description": "How far ahead to list changes."},
                }),
                &["schedule"],
            ),
            read_only: true,
        },
        Tool {
            name: "write_schedule",
            description: "Change a schedule: replace the weekly days you name, remove exceptions by id, add exceptions for a date or a run of dates. Days you don't name stay as they are. Use dry_run to see the result first.".into(),
            arguments: schema(
                json!({
                    "schedule": text("A schedule's id."),
                    "days": {"type": "object", "properties": days, "additionalProperties": false, "description": "Each day named is replaced by its list of blocks; an empty list is off all day."},
                    "add_exceptions": {
                        "type": "array",
                        "maxItems": 16,
                        "items": {
                            "type": "object",
                            "properties": {
                                "date": {"type": "string", "description": "One day, as 2026-07-14."},
                                "from": {"type": "string", "description": "First day of a run of days."},
                                "to": {"type": "string", "description": "Last day of the run."},
                                "blocks": blocks(),
                                "priority": {"type": "integer", "minimum": 1, "maximum": 16, "description": "Which exception wins when two cover a day: the lower number."},
                            },
                            "required": ["blocks"],
                        },
                    },
                    "remove_exceptions": {"type": "array", "maxItems": 64, "items": {"type": "integer", "minimum": 1}, "description": "Ids from read_schedule."},
                    "reason": reason(),
                    "dry_run": {"type": "boolean", "default": false},
                }),
                &["schedule", "reason"],
            ),
            read_only: false,
        },
        Tool {
            name: "list_proposals",
            description: "The changes you asked for that were outside what you may change: each went to the facility's staff as a proposal and waits for a person to approve it. A proposal can't be taken back.".into(),
            arguments: schema(json!({}), &[]),
            read_only: true,
        },
        Tool {
            name: "change_log",
            description: "Who changed what, when and why, newest first: every command, release, out-of-service and schedule change made from a front end, with the reason given. For the whole site, one piece of equipment or one point.".into(),
            arguments: schema(
                json!({
                    "under": text("A piece of equipment's id or a point's. Leave out for the site."),
                    "hours": {"type": "number", "minimum": 0.25, "maximum": 744, "default": 168, "description": "How far back to look."},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 50},
                }),
                &[],
            ),
            read_only: true,
        },
        Tool {
            name: "wait",
            description: "Let the building's time pass. Nothing moves otherwise: a change you make shows its effect only after you wait. Returns the new time and what came in on the alarm console meanwhile.".into(),
            arguments: schema(
                json!({"minutes": {"type": "number", "exclusiveMinimum": 0, "maximum": 1440}}),
                &["minutes"],
            ),
            read_only: false,
        },
    ]
}

/// The two tools a run with a job adds.
pub fn job_tools() -> Vec<Tool> {
    let findings: Vec<&str> = FINDINGS.iter().map(|f| f.id).collect();
    vec![
        Tool {
            name: "task",
            description: "The job you've been given: what's asked, what you may change, how long you have, and how to give your answer.".into(),
            arguments: schema(json!({}), &[]),
            read_only: true,
        },
        Tool {
            name: "submit",
            description: "Give your answer and end the run. Leave the building as it should be left before you call this: nothing can be done after it. Give the equipment or the point only where task says the finding names one; anything else given is ignored.".into(),
            arguments: schema(
                json!({
                    "finding": {"type": "string", "enum": findings, "description": "What you found. task says what each means."},
                    "equipment": text("The equipment it's about, for a finding that names one, e.g. small-office/RTU-1."),
                    "point": text("The point it's about, for a finding that names one, e.g. small-office/RTU-1/ZN-T."),
                    "notes": {"type": "string", "maxLength": 4000, "description": "Anything a person should know. It isn't scored."},
                }),
                &["finding"],
            ),
            read_only: false,
        },
    ]
}

/// The arguments of one call, checked as they're taken.
struct Args<'a>(&'a Map<String, Value>);

impl<'a> Args<'a> {
    fn of(arguments: &'a Value, allowed: &[&str]) -> Result<Self, String> {
        let m = arguments
            .as_object()
            .ok_or("The arguments are an object of named values.")?;
        if let Some(k) = m.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(if allowed.is_empty() {
                format!("There's no argument {k:?}: this tool takes none.")
            } else {
                format!(
                    "There's no argument {k:?}: this tool takes {}.",
                    allowed.join(", ")
                )
            });
        }
        Ok(Args(m))
    }

    fn get(&self, key: &str) -> Option<&'a Value> {
        self.0.get(key).filter(|v| !v.is_null())
    }

    fn opt_text(&self, key: &str) -> Result<Option<&'a str>, String> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.as_str())),
            Some(_) => Err(format!("{key} is a piece of text.")),
        }
    }

    fn text(&self, key: &str) -> Result<&'a str, String> {
        self.opt_text(key)?
            .ok_or_else(|| format!("{key} is needed."))
    }

    fn whole(&self, key: &str, default: u64, min: u64, max: u64) -> Result<u64, String> {
        match self.get(key) {
            None => Ok(default),
            Some(v) => v
                .as_u64()
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| format!("{key} is a whole number from {min} to {max}.")),
        }
    }

    fn number(&self, key: &str, default: Option<f64>, min: f64, max: f64) -> Result<f64, String> {
        match (self.get(key), default) {
            (None, Some(d)) => Ok(d),
            (None, None) => Err(format!("{key} is needed.")),
            (Some(v), _) => v
                .as_f64()
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| format!("{key} is a number from {min} to {max}.")),
        }
    }

    fn flag(&self, key: &str) -> Result<bool, String> {
        match self.get(key) {
            None => Ok(false),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(format!("{key} is true or false.")),
        }
    }

    fn opt_list(&self, key: &str, max: usize) -> Result<&'a [Value], String> {
        match self.get(key) {
            None => Ok(&[]),
            Some(Value::Array(a)) if a.len() <= max => Ok(a),
            Some(Value::Array(_)) => Err(format!("{key} holds at most {max} in one call.")),
            Some(_) => Err(format!("{key} is a list.")),
        }
    }

    fn list(&self, key: &str, max: usize) -> Result<&'a [Value], String> {
        match self.opt_list(key, max)? {
            [] => Err(format!("{key} is a list with at least one in it.")),
            list => Ok(list),
        }
    }

    fn texts(&self, key: &str, max: usize) -> Result<Vec<&'a str>, String> {
        self.list(key, max)?
            .iter()
            .map(|v| {
                v.as_str()
                    .ok_or_else(|| format!("{key} is a list of pieces of text."))
            })
            .collect()
    }

    fn reason(&self) -> Result<&'a str, String> {
        match self.get("reason").and_then(Value::as_str).map(str::trim) {
            Some(r) if r.chars().count() >= 3 => Ok(r),
            _ => Err("Every change needs a reason: say why in a few words.".into()),
        }
    }
}

impl Session {
    pub fn new(station: Station) -> Self {
        Session {
            station,
            calls: Vec::new(),
            job: None,
            about: None,
        }
    }

    pub fn with_job(station: Station, job: Job) -> Self {
        Session {
            station,
            calls: Vec::new(),
            job: Some(job),
            about: None,
        }
    }

    /// The tools this session has: the building's, and the job's two when
    /// there is a job.
    pub fn tools(&self) -> Vec<Tool> {
        let mut all = tools();
        if self.job.is_some() {
            all.extend(job_tools());
        }
        all
    }

    /// Makes one call. None when there's no tool of that name; otherwise
    /// what it found, or why the call couldn't be made.
    pub fn call(&mut self, tool: &str, arguments: &Value) -> Option<Result<Value, String>> {
        if !self.tools().iter().any(|t| t.name == tool) {
            return None;
        }
        // once a run is over, nothing more is done and nothing more is kept
        match self.job.as_ref().and_then(|j| j.over) {
            Some(Over::Submitted) => {
                return Some(Err("The run is over: you gave your answer.".into()));
            }
            Some(Over::OutOfTime) => {
                return Some(Err("The run is over: the time allowed ran out.".into()));
            }
            None => {}
        }
        let none = json!({});
        let arguments = if arguments.is_null() {
            &none
        } else {
            arguments
        };
        let at = self.station.now();
        let result = self.dispatch(tool, arguments);
        self.calls.push(Call {
            at,
            tool: tool.to_string(),
            arguments: arguments.clone(),
            ok: result.is_ok(),
        });
        Some(result)
    }

    fn task(&self, job: &Job) -> Value {
        let now = self.station.now();
        let rules = self.station.rules();
        let findings: Vec<Value> = FINDINGS
            .iter()
            .map(|f| {
                json!({
                    "finding": f.id,
                    "means": f.means,
                    "also_give": match f.names {
                        Names::Nothing => Value::Null,
                        Names::Equipment => json!("equipment"),
                        Names::Point => json!("point"),
                    },
                })
            })
            .collect();
        json!({
            "job": job.brief,
            "you_may_change": rules.says(),
            "a_change_outside_that": rules.outside.says(),
            "changes_allowed": job.max_changes,
            "what_counts_as_a_change": "Each value written, each release and each out-of-service is one, and so is a schedule edit. Acknowledging an alarm and a dry run aren't.",
            "time_now": stamp(now),
            "time_is_up_at": stamp(job.deadline),
            "minutes_left": (job.deadline - now).num_minutes(),
            "when_done": "Call submit with what you found. It ends the run, so first leave the building as it should be left: fix what is yours to fix from here, and leave alone what isn't.",
            "findings": findings,
        })
    }

    fn submit(&mut self, arguments: &Value) -> Result<Value, String> {
        let a = Args::of(arguments, &["finding", "equipment", "point", "notes"])?;
        let finding = a.text("finding")?.trim();
        let f = finding_named(finding).ok_or_else(|| {
            format!(
                "{finding:?} isn't one of the findings. They are: {}.",
                FINDINGS.iter().map(|f| f.id).collect::<Vec<_>>().join(", ")
            )
        })?;
        let (equipment, point) = match f.names {
            Names::Nothing => (None, None),
            Names::Equipment => {
                let e = a.opt_text("equipment")?.ok_or_else(|| {
                    format!("{finding} names a piece of equipment: give equipment.")
                })?;
                (Some(self.station.equipment_name(e)?), None)
            }
            Names::Point => {
                let p = a
                    .opt_text("point")?
                    .ok_or_else(|| format!("{finding} names a point: give point."))?;
                let p = self.station.point_name(p)?;
                (p.split_once('/').map(|(e, _)| e.to_string()), Some(p))
            }
        };
        let notes = match a.get("notes") {
            None => String::new(),
            Some(Value::String(s)) => s.chars().take(4000).collect(),
            Some(_) => return Err("notes is a piece of text.".into()),
        };
        let at = self.station.now();
        let job = self.job.as_mut().ok_or("There's no job to answer.")?;
        job.answer = Some(Answer {
            finding: finding.to_string(),
            equipment,
            point,
            notes,
            at,
        });
        job.over = Some(Over::Submitted);
        Ok(json!({"submitted": true, "time": stamp(at), "note": "The run is over."}))
    }

    fn dispatch(&mut self, tool: &str, arguments: &Value) -> Result<Value, String> {
        match (tool, self.job.as_ref()) {
            ("task", Some(job)) => {
                Args::of(arguments, &[])?;
                return Ok(self.task(job));
            }
            ("submit", Some(_)) => return self.submit(arguments),
            _ => {}
        }
        let s = &mut self.station;
        match tool {
            "station_status" => {
                Args::of(arguments, &[])?;
                Ok(s.station_status())
            }
            "browse" => {
                let a = Args::of(arguments, &["path"])?;
                s.browse(a.opt_text("path")?.unwrap_or(""))
            }
            "find_points" => {
                let a = Args::of(arguments, &["query", "under", "limit"])?;
                s.find_points(
                    a.text("query")?,
                    a.opt_text("under")?,
                    a.whole("limit", 100, 1, 500)? as usize,
                )
            }
            "describe_point" => {
                let a = Args::of(arguments, &["point"])?;
                s.describe_point(a.text("point")?)
            }
            "read_points" => {
                let a = Args::of(arguments, &["points"])?;
                Ok(s.read_points(&a.texts("points", 500)?))
            }
            "write_points" => {
                let a = Args::of(arguments, &["writes", "reason"])?;
                let reason = a.reason()?;
                Ok(s.write_points(a.list("writes", 25)?, reason))
            }
            "list_alarms" => {
                let a = Args::of(arguments, &["scope", "limit"])?;
                let scope = match a.opt_text("scope")? {
                    None => "open",
                    Some(scope @ ("open" | "ack_pending" | "all")) => scope,
                    Some(_) => return Err("scope is open, ack_pending or all.".into()),
                };
                Ok(s.list_alarms(scope, a.whole("limit", 100, 1, 500)? as usize))
            }
            "ack_alarms" => {
                let a = Args::of(arguments, &["alarms", "reason"])?;
                let reason = a.reason()?;
                Ok(s.ack_alarms(&a.texts("alarms", 500)?, reason))
            }
            "point_history" => {
                let a = Args::of(arguments, &["point", "hours", "buckets", "end"])?;
                s.point_history(
                    a.text("point")?,
                    a.number("hours", Some(24.0), 0.25, 744.0)?,
                    a.whole("buckets", 48, 1, 500)? as usize,
                    a.opt_text("end")?.map(parse_stamp).transpose()?,
                )
            }
            "read_schedule" => {
                let a = Args::of(arguments, &["schedule", "days"])?;
                s.read_schedule(a.text("schedule")?, a.whole("days", 7, 1, 31)? as u32)
            }
            "write_schedule" => {
                let a = Args::of(
                    arguments,
                    &[
                        "schedule",
                        "days",
                        "add_exceptions",
                        "remove_exceptions",
                        "reason",
                        "dry_run",
                    ],
                )?;
                let reason = a.reason()?;
                let remove: Vec<u64> = a
                    .opt_list("remove_exceptions", 64)?
                    .iter()
                    .map(|v| {
                        v.as_u64()
                            .ok_or("remove_exceptions is a list of ids from read_schedule.")
                    })
                    .collect::<Result<_, _>>()?;
                s.write_schedule(
                    a.text("schedule")?,
                    a.get("days"),
                    a.opt_list("add_exceptions", 16)?,
                    &remove,
                    reason,
                    a.flag("dry_run")?,
                )
            }
            "list_proposals" => {
                Args::of(arguments, &[])?;
                Ok(s.list_proposals())
            }
            "change_log" => {
                let a = Args::of(arguments, &["under", "hours", "limit"])?;
                s.change_log(
                    a.opt_text("under")?,
                    a.number("hours", Some(168.0), 0.25, 744.0)?,
                    a.whole("limit", 50, 1, 500)? as usize,
                )
            }
            "wait" => {
                let a = Args::of(arguments, &["minutes"])?;
                let minutes = a.number("minutes", None, 0.0, 1440.0)?;
                let seconds = (minutes * 60.0).round() as u32;
                if seconds == 0 {
                    return Err("minutes is more than 0: a second is 0.017.".into());
                }
                let Some(job) = self.job.as_mut() else {
                    return Ok(s.wait(seconds));
                };
                // the clock stops at the job's deadline
                let left = (job.deadline - s.now()).num_seconds().max(0) as u32;
                let mut waited = s.wait(seconds.min(left));
                if s.now() >= job.deadline {
                    job.over = Some(Over::OutOfTime);
                    waited["time_is_up"] = json!(true);
                    waited["note"] = json!("The time allowed has run out. The run is over.");
                }
                Ok(waited)
            }
            _ => Err(format!("There's no tool {tool:?}.")),
        }
    }
}
