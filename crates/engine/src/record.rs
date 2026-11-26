//! What a run leaves behind for whoever judges it: the record of everything
//! that happened to the building, and the measures of how it fared.
//!
//! The record is off until [`Simulation::keep_record`](crate::Simulation::keep_record)
//! is called, and then nothing is dropped from it, unlike the app's log,
//! which keeps its last few hundred lines. The measures are always kept:
//! they are a handful of sums.
//!
//! Both are the building's own account. Nothing in them comes from what an
//! operator or an agent says it did.

use bask_points::{Author, Change, EventState, PointRef, WriteRecord};
use chrono::NaiveDateTime;

/// One thing that happened, and when on the building's clock.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub at: NaiveDateTime,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// A point changed from outside its controller's program: by a BACnet
    /// client, the app, an agent, or the run's own setup.
    Write {
        by: Author,
        /// Index of the device in the point database.
        device: u16,
        /// Index of the object in the device, or None for the device itself.
        object: Option<u16>,
        change: Change,
        reason: Option<String>,
    },
    /// A point went into alarm, or into fault. `state` is where it went:
    /// high or low limit for a point with limits, fault for one that's
    /// unreliable, plain alarm for the rest.
    Alarm {
        point: PointRef,
        state: EventState,
    },
    /// A point in alarm or fault went back to normal.
    Normal {
        point: PointRef,
    },
    /// A controller dropped off the network (false) or came back.
    Comms {
        /// Index of the device in the point database.
        device: u16,
        online: bool,
    },
    Scenario {
        id: String,
        phase: Phase,
    },
    /// The building went occupied (true) or unoccupied.
    Occupied(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Started,
    /// Stopped by hand: its effects fade out over its ramp.
    Stopped,
    /// Ran its time.
    Over,
}

impl From<WriteRecord> for Event {
    fn from(w: WriteRecord) -> Self {
        Event {
            at: w.at,
            what: What::Write {
                by: w.by,
                device: w.device,
                object: w.object,
                change: w.change,
                reason: w.reason,
            },
        }
    }
}

/// How the building has fared since it was built, as running totals. Take
/// one at the start of the stretch you care about and another at the end;
/// [`Measures::since`] is the stretch between them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measures {
    /// Sim seconds run.
    pub seconds: f64,
    /// Electricity used, from the loads themselves and not the meter's
    /// point, so a failed or overridden meter doesn't change it.
    pub kwh: f64,
    /// Gas burned.
    pub therms: f64,
    /// Rooftop compressor stages and chillers started.
    pub compressor_starts: u64,
    pub zones: Vec<ZoneMeasures>,
}

/// One zone's comfort. It's judged against the occupied setpoints the zone
/// was built with, and only while people are in it, so widening a setpoint
/// or calling the building unoccupied doesn't make an uncomfortable room
/// count as comfortable.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ZoneMeasures {
    /// The zone's id in its package.
    pub zone: String,
    /// The (cooling, heating) setpoints it's judged against, or None for a
    /// zone nothing conditions.
    pub band: Option<(f64, f64)>,
    /// Hours with people in it.
    pub occupied_h: f64,
    /// Degree-hours above the cooling setpoint, with people in it.
    pub warm_deg_h: f64,
    /// Degree-hours below the heating setpoint, with people in it.
    pub cold_deg_h: f64,
}

impl Measures {
    /// The stretch from `earlier` to this one, both taken from the same
    /// building.
    pub fn since(&self, earlier: &Measures) -> Measures {
        Measures {
            seconds: self.seconds - earlier.seconds,
            kwh: self.kwh - earlier.kwh,
            therms: self.therms - earlier.therms,
            compressor_starts: self.compressor_starts - earlier.compressor_starts,
            zones: self
                .zones
                .iter()
                .zip(&earlier.zones)
                .map(|(now, then)| ZoneMeasures {
                    zone: now.zone.clone(),
                    band: now.band,
                    occupied_h: now.occupied_h - then.occupied_h,
                    warm_deg_h: now.warm_deg_h - then.warm_deg_h,
                    cold_deg_h: now.cold_deg_h - then.cold_deg_h,
                })
                .collect(),
        }
    }

    /// Degree-hours outside the band, warm and cold, over every zone.
    pub fn discomfort_deg_h(&self) -> f64 {
        self.zones.iter().map(|z| z.warm_deg_h + z.cold_deg_h).sum()
    }
}
