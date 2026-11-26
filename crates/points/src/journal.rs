//! The journal: every change made to a point from outside its controller's
//! own program, with who made it and why.
//!
//! It is off until [`PointDb::keep_journal`] is called, because the desktop
//! app runs for days and has its own short log. A test run turns it on and
//! reads it back to see what was done to the building: nothing is dropped,
//! so a run should take what's there ([`PointDb::take_journal`]) as it goes.
//!
//! Only changes that took are recorded. A refused write leaves no entry.

use crate::{EventState, PointDb, PointRef, PointValue, WriteError};
use chrono::NaiveDateTime;
use std::fmt;
use std::net::IpAddr;

/// Who changed a point.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Author {
    /// A BACnet client, by its address.
    Bacnet(IpAddr),
    /// The simulator's own window or terminal.
    App,
    /// A named agent or tool working the building.
    Agent(String),
    /// A person at a front end, by name: who a run's planted history says
    /// made a change before the agent took the seat.
    Operator(String),
    /// Part of how a run was set up, before anyone worked it: an override
    /// someone "left behind", a setting planted wrong.
    Setup,
}

impl fmt::Display for Author {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Author::Bacnet(ip) => write!(f, "{ip}"),
            Author::App => f.write_str("the app"),
            Author::Agent(name) | Author::Operator(name) => f.write_str(name),
            Author::Setup => f.write_str("setup"),
        }
    }
}

/// What was changed.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// present-value. No `value` is a release. `priority` is the slot
    /// written (1–16) on a commandable point, and None on one without a
    /// priority array.
    PresentValue {
        value: Option<PointValue>,
        priority: Option<u8>,
    },
    RelinquishDefault(PointValue),
    OutOfService(bool),
    /// An alarm acknowledged, by the state it had gone to.
    Acknowledged(EventState),
    /// Anything else a client may write (a schedule, a trend log's
    /// settings, alarm limits, a description), in the server's words.
    Property(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct WriteRecord {
    /// The building's time when it was made.
    pub at: NaiveDateTime,
    pub by: Author,
    /// Index of the device in [`PointDb::devices`].
    pub device: u16,
    /// Index of the object in the device, or None for the device itself.
    pub object: Option<u16>,
    pub change: Change,
    /// Why, when whoever made it said.
    pub reason: Option<String>,
}

impl WriteRecord {
    pub fn point(&self) -> Option<PointRef> {
        self.object.map(|object| PointRef {
            device: self.device,
            object,
        })
    }
}

impl PointDb {
    /// Starts keeping the journal. What was already there stays.
    pub fn keep_journal(&mut self) {
        self.journal.get_or_insert_with(Vec::new);
    }

    pub fn keeps_journal(&self) -> bool {
        self.journal.is_some()
    }

    /// The changes journaled since the last call, oldest first.
    pub fn take_journal(&mut self) -> Vec<WriteRecord> {
        self.journal
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// Journals a change that has already been made (the BACnet server's
    /// own write paths use this). Does nothing while the journal is off.
    pub fn record(
        &mut self,
        by: Author,
        device: u16,
        object: Option<u16>,
        change: Change,
        reason: Option<String>,
    ) {
        let at = self.time();
        if let Some(journal) = self.journal.as_mut() {
            journal.push(WriteRecord {
                at,
                by,
                device,
                object,
                change,
                reason,
            });
        }
    }

    /// Writes a point's present value the way a BACnet client's
    /// WriteProperty would, and journals it. No `value` releases; no
    /// `priority` on a commandable point is priority 16.
    pub fn write_value(
        &mut self,
        r: PointRef,
        value: Option<PointValue>,
        priority: Option<u8>,
        by: Author,
        reason: Option<String>,
    ) -> Result<(), WriteError> {
        let o = self.obj_mut(r);
        o.write_present_value(value, priority)?;
        let change = Change::PresentValue {
            // what the point took: 1 for "on" becomes the binary it means
            value: value.map(|v| o.coerce(v).unwrap_or(v)),
            priority: o.commandable.then(|| priority.unwrap_or(16)),
        };
        self.record(by, r.device, Some(r.object), change, reason);
        Ok(())
    }

    /// Takes a point out of service, or puts it back, and journals it.
    pub fn write_out_of_service(
        &mut self,
        r: PointRef,
        out_of_service: bool,
        by: Author,
        reason: Option<String>,
    ) {
        let now = self.time();
        let o = self.obj_mut(r);
        o.out_of_service = out_of_service;
        // a schedule back in service follows its hours at once
        o.refresh_schedule(now);
        self.record(
            by,
            r.device,
            Some(r.object),
            Change::OutOfService(out_of_service),
            reason,
        );
    }

    /// [`PointDb::acknowledge`], journaled when there was something to
    /// acknowledge.
    pub fn acknowledge_by(
        &mut self,
        r: PointRef,
        state: EventState,
        by: Author,
        reason: Option<String>,
    ) -> bool {
        let done = self.acknowledge(r, state);
        if done {
            self.record(
                by,
                r.device,
                Some(r.object),
                Change::Acknowledged(state),
                reason,
            );
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BacDevice, BacObject, ObjectType};
    use chrono::NaiveDate;

    fn db() -> PointDb {
        let mut db = PointDb::new(2000);
        db.devices.push(BacDevice {
            instance: 1,
            name: "RTU-1".into(),
            description: String::new(),
            location: String::new(),
            model_name: String::new(),
            mac: None,
            online: true,
            objects: vec![
                BacObject::new(
                    ObjectType::BinaryOutput,
                    1,
                    "SF-C",
                    PointValue::Binary(false),
                ),
                BacObject::new(ObjectType::AnalogInput, 1, "ZN-T", PointValue::Real(72.0)),
            ],
            database_revision: 0,
        });
        db
    }

    const SF_C: PointRef = PointRef {
        device: 0,
        object: 0,
    };
    const ZN_T: PointRef = PointRef {
        device: 0,
        object: 1,
    };

    fn agent() -> Author {
        Author::Agent("agent".into())
    }

    #[test]
    fn nothing_is_kept_until_asked() {
        let mut db = db();
        db.write_value(SF_C, Some(PointValue::Binary(true)), Some(8), agent(), None)
            .unwrap();
        assert!(!db.keeps_journal());
        assert!(db.take_journal().is_empty());
        // the write itself still took
        assert!(db.read_bool(SF_C));
    }

    #[test]
    fn a_write_is_journaled_with_its_time_author_and_reason() {
        let mut db = db();
        db.keep_journal();
        let at = NaiveDate::from_ymd_opt(2026, 7, 14)
            .unwrap()
            .and_hms_opt(9, 30, 0)
            .unwrap();
        db.tick(at);
        // a client's 1 for "on", at no stated priority
        db.write_value(
            SF_C,
            Some(PointValue::Multi(1)),
            None,
            agent(),
            Some("the room is hot".into()),
        )
        .unwrap();
        db.write_value(SF_C, None, Some(16), Author::App, None)
            .unwrap();
        let journal = db.take_journal();
        assert_eq!(journal.len(), 2);
        assert_eq!(
            journal[0],
            WriteRecord {
                at,
                by: agent(),
                device: 0,
                object: Some(0),
                change: Change::PresentValue {
                    value: Some(PointValue::Binary(true)),
                    priority: Some(16),
                },
                reason: Some("the room is hot".into()),
            }
        );
        assert_eq!(journal[0].point(), Some(SF_C));
        assert_eq!(
            journal[1].change,
            Change::PresentValue {
                value: None,
                priority: Some(16)
            }
        );
        // taken once
        assert!(db.take_journal().is_empty());
    }

    #[test]
    fn a_refused_write_leaves_no_entry() {
        let mut db = db();
        db.keep_journal();
        // a sensor in service can't be written
        assert_eq!(
            db.write_value(ZN_T, Some(PointValue::Real(60.0)), None, agent(), None),
            Err(WriteError::WriteAccessDenied)
        );
        // and priority 6 is reserved
        assert!(
            db.write_value(SF_C, Some(PointValue::Binary(true)), Some(6), agent(), None)
                .is_err()
        );
        assert!(db.take_journal().is_empty());

        db.write_out_of_service(ZN_T, true, agent(), None);
        db.write_value(ZN_T, Some(PointValue::Real(60.0)), None, agent(), None)
            .unwrap();
        let journal = db.take_journal();
        assert_eq!(journal[0].change, Change::OutOfService(true));
        assert_eq!(
            journal[1].change,
            Change::PresentValue {
                value: Some(PointValue::Real(60.0)),
                priority: None
            }
        );
    }
}
