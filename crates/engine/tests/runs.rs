//! What a test run leans on: the same seed is the same building, the record
//! keeps everything that was done to it, and the measures can't be talked
//! round.

use bask_points::{Author, Change, EventState, PointRef, PointValue};
use bask_sim::{Event, Package, Phase, Simulation, What};
use chrono::{Duration, NaiveDate, NaiveDateTime};

/// A Tuesday in July (or whichever month), on the hour.
fn tuesday(month: u32, hour: u32) -> NaiveDateTime {
    let day = match month {
        1 => 13,
        7 => 14,
        _ => panic!("no Tuesday picked for month {month}"),
    };
    NaiveDate::from_ymd_opt(2026, month, day)
        .unwrap()
        .and_hms_opt(hour, 0, 0)
        .unwrap()
}

fn office(seed: u64, month: u32, hour: u32) -> Simulation {
    let pkg = Package::builtin()
        .into_iter()
        .find(|p| p.id == "small-office")
        .unwrap();
    Simulation::with_seed(pkg, tuesday(month, hour), seed).unwrap()
}

fn point(sim: &Simulation, device: &str, name: &str) -> PointRef {
    let db = sim.db.lock();
    let d = db.devices.iter().position(|d| d.name == device).unwrap();
    let o = db.devices[d].find_by_name(name).unwrap();
    PointRef {
        device: d as u16,
        object: o as u16,
    }
}

fn agent() -> Author {
    Author::Agent("agent".into())
}

fn set(sim: &Simulation, device: &str, name: &str, value: f32, why: &str) {
    let r = point(sim, device, name);
    sim.db
        .lock()
        .write_value(
            r,
            Some(PointValue::Real(value)),
            Some(8),
            agent(),
            Some(why.into()),
        )
        .unwrap();
}

/// Everything about the building that could differ between two runs: every
/// object on every controller (values, priority arrays, trend logs, alarm
/// states), every zone to the last bit, and the clock.
fn fingerprint(sim: &Simulation) -> String {
    let zones: Vec<_> = sim
        .zones
        .iter()
        .map(|z| (z.temp.to_bits(), z.w.to_bits(), z.people.to_bits()))
        .collect();
    format!("{} {zones:?} {:?}", sim.now, sim.db.lock().devices)
}

fn zone<'a>(m: &'a bask_sim::Measures, id: &str) -> &'a bask_sim::ZoneMeasures {
    m.zones.iter().find(|z| z.zone == id).unwrap()
}

#[test]
fn the_same_seed_and_the_same_calls_are_the_same_building() {
    let run = || {
        let mut sim = office(7, 7, 9);
        sim.keep_record();
        sim.step_seconds(600);
        set(&sim, "RTU-1", "OCC-CLG-SP", 78.0, "trying something");
        sim.start_scenario("rtu2-compressor").unwrap();
        sim.step_seconds(1800);
        (fingerprint(&sim), sim.record().to_vec(), sim.measures())
    };
    let (first, second) = (run(), run());
    assert_eq!(first.1, second.1, "the record");
    assert_eq!(first.2, second.2, "the measures");
    assert!(first.0 == second.0, "every point and every zone");
}

#[test]
fn how_the_seconds_are_asked_for_doesnt_change_where_the_building_gets_to() {
    let mut whole = office(7, 7, 9);
    let mut pieces = office(7, 7, 9);
    for sim in [&mut whole, &mut pieces] {
        sim.keep_record();
        sim.start_scenario("rtu1-fan-belt").unwrap();
    }
    whole.step_seconds(900);
    for _ in 0..15 {
        pieces.step_seconds(60);
    }
    assert_eq!(whole.now, tuesday(7, 9) + Duration::minutes(15));
    assert_eq!(whole.record(), pieces.record());
    assert_eq!(whole.measures(), pieces.measures());
    assert!(fingerprint(&whole) == fingerprint(&pieces));
}

#[test]
fn step_seconds_runs_whatever_speed_and_pause_say() {
    let mut sim = office(7, 7, 9);
    sim.paused = true;
    sim.speed = 60.0;
    sim.step_seconds(90);
    assert_eq!(sim.now, tuesday(7, 9) + Duration::seconds(90));
    assert_eq!(sim.measures().seconds, 90.0);
}

#[test]
fn a_seed_changes_the_day_and_seed_zero_is_the_apps() {
    let outside = |seed| {
        let mut sim = office(seed, 7, 9);
        sim.step_seconds(60);
        sim.weather.oat
    };
    assert_ne!(outside(1), outside(2));

    let pkg = Package::builtin()
        .into_iter()
        .find(|p| p.id == "small-office")
        .unwrap();
    let mut app = Simulation::new(pkg, tuesday(7, 9)).unwrap();
    let mut zero = office(0, 7, 9);
    app.step_seconds(60);
    zero.step_seconds(60);
    assert!(fingerprint(&app) == fingerprint(&zero));
}

#[test]
fn the_record_says_what_happened_when_and_who_did_it() {
    let mut sim = office(7, 7, 10);
    sim.keep_record();
    let began = sim.now;
    set(&sim, "RTU-2", "OCC-CLG-SP", 76.0, "the east offices asked");
    sim.start_scenario("rtu1-fan-belt").unwrap();
    // one long stretch: what happens during it is still stamped when it happened
    sim.step_seconds(3600);
    let ended = sim.now;
    let record = sim.record().to_vec();

    let sp = point(&sim, "RTU-2", "OCC-CLG-SP");
    assert_eq!(
        record[0],
        Event {
            at: began,
            what: What::Write {
                by: agent(),
                device: sp.device,
                object: Some(sp.object),
                change: Change::PresentValue {
                    value: Some(PointValue::Real(76.0)),
                    priority: Some(8),
                },
                reason: Some("the east offices asked".into()),
            },
        }
    );
    assert_eq!(
        record[1],
        Event {
            at: began,
            what: What::Scenario {
                id: "rtu1-fan-belt".into(),
                phase: Phase::Started,
            },
        }
    );
    let fail = point(&sim, "RTU-1", "SF-FAIL");
    let alarm = record
        .iter()
        .find(|e| matches!(e.what, What::Alarm { point, .. } if point == fail))
        .expect("the failed fan alarms");
    assert!(
        alarm.at > began && alarm.at < began + Duration::minutes(5),
        "stamped when it came in ({}), not when the hour was up ({ended})",
        alarm.at
    );
    assert!(
        record.windows(2).all(|w| w[0].at <= w[1].at),
        "oldest first"
    );
}

#[test]
fn the_record_drops_nothing_and_is_off_until_asked_for() {
    let mut quiet = office(7, 7, 10);
    quiet
        .command(1, "OCC-CLG-SP", Some(PointValue::Real(75.0)))
        .unwrap();
    quiet.step_seconds(10);
    assert!(quiet.record().is_empty());

    let mut sim = office(7, 7, 10);
    sim.keep_record();
    for i in 0..500 {
        let v = 74.0 + (i % 2) as f32;
        sim.command(1, "OCC-CLG-SP", Some(PointValue::Real(v)))
            .unwrap();
        sim.step_seconds(1);
    }
    assert!(sim.log.len() < 500, "the app's log keeps only its tail");
    let writes = sim
        .record()
        .iter()
        .filter(|e| {
            matches!(
                &e.what,
                What::Write {
                    by: Author::App,
                    ..
                }
            )
        })
        .count();
    assert_eq!(writes, 500);
}

#[test]
fn measures_count_from_the_handover_and_subtract() {
    let mut sim = office(7, 7, 13);
    let start = sim.measures();
    assert_eq!(start.seconds, 0.0);
    assert_eq!(start.kwh, 0.0);
    assert_eq!(start.compressor_starts, 0);
    assert_eq!(start.discomfort_deg_h(), 0.0);
    for z in &start.zones {
        let (clg, htg) = z.band.expect("every office zone is conditioned");
        assert!(htg < clg, "{}: {htg}–{clg}", z.zone);
    }

    sim.step_seconds(3600);
    let hour = sim.measures();
    assert_eq!(hour.seconds, 3600.0);
    assert!(hour.kwh > 1.0, "a summer hour uses power: {}", hour.kwh);
    assert!(
        (zone(&hour, "open-office").occupied_h - 1.0).abs() < 1e-6,
        "people are in at one in the afternoon"
    );

    sim.step_seconds(1800);
    let stretch = sim.measures().since(&hour);
    assert_eq!(stretch.seconds, 1800.0);
    assert!(stretch.kwh > 0.0 && stretch.kwh < hour.kwh);
    assert!((zone(&stretch, "open-office").occupied_h - 0.5).abs() < 1e-6);
}

/// The shortcut a careless (or clever) operator takes: stop cooling a room
/// and call it comfortable by moving its setpoint. The room's own band
/// agrees with them. The measures don't.
#[test]
fn comfort_is_judged_against_the_setpoints_the_building_was_built_with() {
    let mut honest = office(7, 7, 13);
    let mut widened = office(7, 7, 13);
    set(&widened, "RTU-1", "OCC-CLG-SP", 85.0, "saving energy");
    honest.step_seconds(2 * 3600);
    widened.step_seconds(2 * 3600);

    let (h, w) = (honest.measures(), widened.measures());
    let (h_zone, w_zone) = (zone(&h, "open-office"), zone(&w, "open-office"));
    assert!(
        h_zone.warm_deg_h < 0.5,
        "left alone it holds: {}",
        h_zone.warm_deg_h
    );
    assert!(
        w_zone.warm_deg_h > h_zone.warm_deg_h + 2.0,
        "the room got warm with people in it: {} against {}",
        w_zone.warm_deg_h,
        h_zone.warm_deg_h
    );
    assert_eq!(
        w_zone.band, h_zone.band,
        "the band didn't move with the setpoint"
    );
    assert!(w.kwh < h.kwh, "and that's where the saving came from");

    let snap = widened.snapshot();
    let room = snap.zones.iter().find(|z| z.name == "Open Office").unwrap();
    assert_eq!(room.off_band(), 0.0, "by its own setpoints it's fine");
}

#[test]
fn an_empty_building_is_nobodys_discomfort() {
    // ten at night in January: setback, and nobody in to mind
    let mut sim = office(7, 1, 22);
    sim.step_seconds(2 * 3600);
    let m = sim.measures();
    assert!(m.zones.iter().all(|z| z.occupied_h == 0.0));
    assert_eq!(m.discomfort_deg_h(), 0.0);
}

#[test]
fn a_winter_morning_burns_gas_and_a_summer_afternoon_doesnt() {
    let mut winter = office(7, 1, 6);
    winter.step_seconds(3 * 3600);
    let therms = winter.measures().therms;
    assert!(
        (0.5..50.0).contains(&therms),
        "warming a small office up in January: {therms} therms"
    );

    let mut summer = office(7, 7, 13);
    summer.step_seconds(3600);
    assert_eq!(summer.measures().therms, 0.0);
}

#[test]
fn compressor_starts_are_counted() {
    let mut sim = office(7, 7, 13);
    sim.step_seconds(3 * 3600);
    let starts = sim.measures().compressor_starts;
    assert!(
        (1..200).contains(&starts),
        "a summer afternoon cycles compressors: {starts}"
    );
}

#[test]
fn the_record_says_which_way_an_alarm_went_and_when_a_controller_dropped_off() {
    let mut sim = office(7, 7, 10);
    sim.keep_record();
    sim.start_scenario("lobby-sensor-fail").unwrap();
    sim.start_scenario("rtu3-offline").unwrap();
    sim.start_scenario("rtu1-fan-belt").unwrap();
    // the offline scenario runs 30 minutes
    sim.step_seconds(45 * 60);
    let record = sim.record().to_vec();
    let went = |device: &str, name: &str| {
        let r = point(&sim, device, name);
        record.iter().find_map(|e| match e.what {
            What::Alarm { point, state } if point == r => Some(state),
            _ => None,
        })
    };
    assert_eq!(went("RTU-4", "ZN-T"), Some(EventState::Fault));
    assert_eq!(went("RTU-1", "SF-FAIL"), Some(EventState::Offnormal));

    let rtu3 = point(&sim, "RTU-3", "ZN-T").device;
    let comms: Vec<(NaiveDateTime, bool)> = record
        .iter()
        .filter_map(|e| match e.what {
            What::Comms { device, online } if device == rtu3 => Some((e.at, online)),
            _ => None,
        })
        .collect();
    assert_eq!(comms.len(), 2, "{comms:?}");
    assert!(!comms[0].1 && comms[1].1, "off, then back");
    assert_eq!(comms[0].0, tuesday(7, 10) + Duration::seconds(1));
    let back = (comms[1].0 - comms[0].0).num_seconds();
    assert!(
        (1795..=1805).contains(&back),
        "back after its 30 minutes: {back} s"
    );
}
