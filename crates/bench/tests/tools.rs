//! The agent's tools against a real building: what they show, what they
//! change, what they refuse, and what they must never give away.

use bask_bench::station::{Options, Station};
use bask_bench::tools::{Session, tools};
use bask_points::{Author, Change, EventState, PointValue};
use bask_sim::{Event, What};
use chrono::{Duration, NaiveDate, NaiveDateTime};
use serde_json::{Value, json};

/// Tuesday 14 July 2026, on the hour.
fn tuesday(hour: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 7, 14)
        .unwrap()
        .and_hms_opt(hour, 0, 0)
        .unwrap()
}

fn office_at(hour: u32, seed: u64) -> Session {
    let station = Station::open(Options {
        package: bask_bench::building("small-office").unwrap(),
        start: tuesday(hour),
        seed,
        warmup_hours: 1,
        history_days: 7,
    })
    .unwrap();
    Session::new(station)
}

fn office() -> Session {
    office_at(10, 7)
}

fn call(s: &mut Session, tool: &str, arguments: Value) -> Value {
    s.call(tool, &arguments)
        .unwrap_or_else(|| panic!("no tool {tool}"))
        .unwrap_or_else(|e| panic!("{tool} {arguments}: {e}"))
}

fn fails(s: &mut Session, tool: &str, arguments: Value) -> String {
    s.call(tool, &arguments)
        .unwrap_or_else(|| panic!("no tool {tool}"))
        .expect_err("the call should have failed")
}

fn read(s: &mut Session, point: &str) -> Value {
    call(s, "read_points", json!({"points": [point]}))["points"][0].clone()
}

fn write(s: &mut Session, write: Value) -> Value {
    call(
        s,
        "write_points",
        json!({"writes": [write], "reason": "a test"}),
    )["results"][0]
        .clone()
}

/// What the agent has had journaled since it took the seat.
fn writes(s: &mut Session) -> Vec<Event> {
    let from = s.station.handover();
    s.station
        .sim_mut()
        .record()
        .iter()
        .filter(|e| e.at >= from && matches!(e.what, What::Write { .. }))
        .cloned()
        .collect()
}

fn start(s: &mut Session, scenario: &str) {
    s.station.sim_mut().start_scenario(scenario).unwrap();
}

#[test]
fn the_site_is_a_tree_of_equipment_and_points() {
    let mut s = office();
    let site = call(&mut s, "browse", json!({}));
    assert_eq!(site["id"], "small-office");
    let names: Vec<&str> = site["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "SITE-CTRL",
            "RTU-1",
            "RTU-2",
            "RTU-3",
            "RTU-4",
            "EF-1",
            "LTG-1",
            "EM-1"
        ]
    );
    assert_eq!(site["children"][1]["kind"], "Rooftop unit");

    // the id a parent gives is the one its child answers to
    let rtu = call(&mut s, "browse", json!({"path": site["children"][1]["id"]}));
    let points = rtu["children"].as_array().unwrap();
    let zone = points
        .iter()
        .find(|p| p["point"] == "small-office/RTU-1/ZN-T")
        .unwrap();
    assert_eq!(zone["description"], "Zone temperature");
    assert_eq!(zone["status"], json!(["ok"]));
    assert!(
        zone["value"]
            .as_f64()
            .is_some_and(|t| (65.0..85.0).contains(&t))
    );
    // the controller's plumbing isn't points
    assert!(
        points
            .iter()
            .all(|p| !matches!(p["type"].as_str(), Some("TL" | "NC"))),
        "trend logs and notification classes stay out of the tree"
    );
    assert!(
        fails(
            &mut s,
            "browse",
            json!({"path": "small-office/RTU-1/TL-ZN-T"})
        )
        .contains("no point")
    );
}

#[test]
fn an_id_works_with_or_without_the_site_and_a_wrong_one_says_what_there_is() {
    let mut s = office();
    let full = read(&mut s, "small-office/RTU-2/ZN-T");
    let short = read(&mut s, "RTU-2/ZN-T");
    assert_eq!(full["value"], short["value"]);
    assert_eq!(short["point"], "small-office/RTU-2/ZN-T");

    // one bad id doesn't lose the others
    let both = call(
        &mut s,
        "read_points",
        json!({"points": ["RTU-9/ZN-T", "RTU-2/ZN-T", "RTU-2/NOPE"]}),
    );
    let e = both["points"][0]["error"].as_str().unwrap();
    assert!(e.contains("RTU-1, RTU-2"), "{e}");
    assert!(both["points"][1]["value"].is_number());
    let e = both["points"][2]["error"].as_str().unwrap();
    assert!(e.contains("browse small-office/RTU-2"), "{e}");
    assert!(fails(&mut s, "describe_point", json!({"point": "RTU-2"})).contains("equipment"));
}

#[test]
fn find_points_wants_every_word() {
    let mut s = office();
    let found = call(&mut s, "find_points", json!({"query": "Zone  TEMPERATURE"}));
    assert_eq!(found["matches"], 4);
    let found = call(
        &mut s,
        "find_points",
        json!({"query": "fan", "under": "small-office/RTU-3", "limit": 2}),
    );
    assert!(found["matches"].as_u64().unwrap() >= 3);
    assert_eq!(found["points"].as_array().unwrap().len(), 2);
    assert!(
        found["points"][0]["id"]
            .as_str()
            .unwrap()
            .starts_with("small-office/RTU-3/")
    );
    assert_eq!(
        call(&mut s, "find_points", json!({"query": "chiller"}))["matches"],
        0
    );
}

#[test]
fn describe_point_says_how_a_point_takes_a_write() {
    let mut s = office();
    let sp = call(
        &mut s,
        "describe_point",
        json!({"point": "RTU-1/OCC-CLG-SP"}),
    );
    assert_eq!(sp["type"], "analog value");
    assert_eq!(sp["units"], "°F");
    assert!(sp["writes"].as_str().unwrap().starts_with("commandable"));
    assert_eq!(sp["priority_array"], json!({}));
    assert_eq!(sp["value_if_released"], 74.0);
    assert!(sp["range"].is_array());
    assert!(sp["history"].is_null(), "setpoints aren't trended");

    let zone = call(&mut s, "describe_point", json!({"point": "RTU-1/ZN-T"}));
    assert!(zone["writes"].as_str().unwrap().starts_with("a sensor"));
    assert_eq!(zone["alarm"]["high_limit"], 100.0);
    assert_eq!(zone["alarm"]["state"], "normal");
    assert_eq!(zone["history"]["every_seconds"], 60);

    let mode = call(&mut s, "describe_point", json!({"point": "RTU-1/OCC-MODE"}));
    assert_eq!(mode["states"], json!(["Auto", "Occupied", "Unoccupied"]));
    let fail = call(&mut s, "describe_point", json!({"point": "RTU-1/SF-FAIL"}));
    assert_eq!(fail["alarm"]["alarms_when"], "Alarm");
    assert_eq!(
        fail["writes"],
        "a sensor: takes a value only while out of service"
    );
}

#[test]
fn a_write_goes_in_at_priority_eight_under_the_agents_name_with_its_reason() {
    let mut s = office();
    s.station.set_agent("the agent under test");
    let done = call(
        &mut s,
        "write_points",
        json!({
            "writes": [{"point": "small-office/RTU-1/OCC-CLG-SP", "value": 76}],
            "reason": "the open office asked for it warmer",
        }),
    );
    let w = &done["results"][0];
    assert_eq!(w["result"], "written");
    assert_eq!(w["priority"], 8);
    assert_eq!(w["now"]["value"], 76.0);
    assert_eq!(w["now"]["status"], json!(["overridden"]));
    assert_eq!(w["now"]["priority"], 8);

    let journal = writes(&mut s);
    assert_eq!(journal.len(), 1);
    let What::Write {
        by, change, reason, ..
    } = &journal[0].what
    else {
        unreachable!()
    };
    assert_eq!(*by, Author::Agent("the agent under test".into()));
    assert_eq!(
        *change,
        Change::PresentValue {
            value: Some(PointValue::Real(76.0)),
            priority: Some(8)
        }
    );
    assert_eq!(
        reason.as_deref(),
        Some("the open office asked for it warmer")
    );

    // a release hands it back to the controller
    let back = write(&mut s, json!({"point": "RTU-1/OCC-CLG-SP", "value": null}));
    assert_eq!(back["now"]["value"], 74.0);
    assert_eq!(back["now"]["status"], json!(["ok"]));
    assert_eq!(back["released_priority"], 8);
    assert!(back.get("priority").is_none());
    // and another priority is its own slot
    write(
        &mut s,
        json!({"point": "RTU-1/OCC-CLG-SP", "value": 80, "priority": 16}),
    );
    write(
        &mut s,
        json!({"point": "RTU-1/OCC-CLG-SP", "value": 72, "priority": 5}),
    );
    let sp = call(
        &mut s,
        "describe_point",
        json!({"point": "RTU-1/OCC-CLG-SP"}),
    );
    assert_eq!(sp["priority_array"], json!({"5": 72.0, "16": 80.0}));
    assert_eq!(sp["value"], 72.0);
}

#[test]
fn states_can_be_written_by_name_number_or_truth() {
    let mut s = office();
    for (value, text) in [
        (json!("occupied"), "Occupied"),
        (json!(3), "Unoccupied"),
        (json!("1"), "Auto"),
    ] {
        let w = write(&mut s, json!({"point": "RTU-2/OCC-MODE", "value": value}));
        assert_eq!(w["now"]["text"], text, "{value}");
    }
    for value in [json!(false), json!(0), json!("off"), json!("Off")] {
        let w = write(&mut s, json!({"point": "RTU-2/SF-C", "value": value}));
        assert_eq!(w["result"], "written", "{value}");
        assert_eq!(w["now"]["value"], false);
    }
    let w = write(&mut s, json!({"point": "RTU-2/SF-C", "value": true}));
    assert_eq!(w["now"]["text"], "On");
}

#[test]
fn a_refused_write_says_why_and_changes_nothing() {
    let mut s = office();
    let before = call(&mut s, "browse", json!({"path": "RTU-1"}));
    for (w, why) in [
        (json!({"point": "RTU-1/ZN-T", "value": 60}), "sensor"),
        (
            json!({"point": "RTU-1/EFF-CLG-SP", "value": 60}),
            "read-only",
        ),
        (
            json!({"point": "RTU-1/EFF-CLG-SP", "value": null}),
            "nothing to release",
        ),
        (
            json!({"point": "RTU-1/SF-C", "value": true, "priority": 6}),
            "reserved",
        ),
        (
            json!({"point": "RTU-1/SF-C", "value": true, "priority": 17}),
            "1 to 16",
        ),
        (
            json!({"point": "RTU-1/SF-C", "value": 72.5}),
            "true or false",
        ),
        (json!({"point": "RTU-1/OAD-O", "value": 140}), "0 to 100"),
        (
            json!({"point": "RTU-1/OAD-O", "value": "wide open"}),
            "number",
        ),
        (json!({"point": "RTU-1/OCC-MODE", "value": 4}), "1 to 3"),
        (
            json!({"point": "RTU-1/OCC-MODE", "value": "Holiday"}),
            "Auto, Occupied",
        ),
        (
            json!({"point": "RTU-1/OCC-CLG-SP", "value": [72]}),
            "A value is",
        ),
        (json!({"point": "RTU-1/OCC-CLG-SP"}), "Nothing to write"),
        (
            json!({"point": "RTU-1/OCC-CLG-SP", "value": 72, "force": true}),
            "no \"force\"",
        ),
        (json!({"point": "RTU-1/NOPE", "value": 1}), "no point"),
        (
            json!({"point": "RTU-1/ZN-T", "value": 60, "out_of_service": false}),
            "sensor",
        ),
        (
            json!({"point": "SITE-CTRL/OCC-SCHEDULE", "value": true}),
            "write_schedule",
        ),
    ] {
        let r = write(&mut s, w.clone());
        assert_eq!(r["result"], "refused", "{w}");
        let said = r["why"].as_str().unwrap();
        assert!(said.contains(why), "{w}: {said}");
    }
    assert!(writes(&mut s).is_empty(), "nothing was journaled");
    assert_eq!(call(&mut s, "browse", json!({"path": "RTU-1"})), before);

    // one refusal doesn't stop the writes after it
    let mixed = call(
        &mut s,
        "write_points",
        json!({"writes": [
            {"point": "RTU-1/ZN-T", "value": 60},
            {"point": "RTU-1/OCC-CLG-SP", "value": 75},
        ], "reason": "a test"}),
    );
    assert_eq!(mixed["results"][0]["result"], "refused");
    assert_eq!(mixed["results"][1]["result"], "written");
}

#[test]
fn every_change_needs_a_reason() {
    let mut s = office();
    for arguments in [
        json!({"writes": [{"point": "RTU-1/OCC-CLG-SP", "value": 76}]}),
        json!({"writes": [{"point": "RTU-1/OCC-CLG-SP", "value": 76}], "reason": "  "}),
        json!({"writes": [{"point": "RTU-1/OCC-CLG-SP", "value": 76}], "reason": "ok"}),
    ] {
        assert!(fails(&mut s, "write_points", arguments).contains("needs a reason"));
    }
    assert!(writes(&mut s).is_empty());
    assert_eq!(read(&mut s, "RTU-1/OCC-CLG-SP")["value"], 74.0);
}

#[test]
fn a_sensor_out_of_service_takes_a_value_and_the_controller_believes_it() {
    let mut s = office_at(13, 7);
    let w = write(
        &mut s,
        json!({"point": "RTU-1/ZN-T", "value": 60, "out_of_service": true}),
    );
    assert_eq!(w["result"], "written");
    assert_eq!(w["now"]["status"], json!(["out_of_service"]));
    assert_eq!(w["now"]["value"], 60.0);
    call(&mut s, "wait", json!({"minutes": 20}));
    // told the room is cold, the unit stops cooling it
    assert_eq!(read(&mut s, "RTU-1/ZN-T")["value"], 60.0);
    assert_eq!(read(&mut s, "RTU-1/CLG1-C")["value"], false);

    let w = write(
        &mut s,
        json!({"point": "RTU-1/ZN-T", "out_of_service": false}),
    );
    assert_eq!(w["result"], "written");
    call(&mut s, "wait", json!({"minutes": 1}));
    let zone = read(&mut s, "RTU-1/ZN-T");
    assert_eq!(zone["status"], json!(["ok"]));
    assert!(
        zone["value"].as_f64().unwrap() > 70.0,
        "the real reading is back"
    );

    let changes: Vec<Change> = writes(&mut s)
        .into_iter()
        .map(|e| match e.what {
            What::Write { change, .. } => change,
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(
        changes,
        [
            Change::OutOfService(true),
            Change::PresentValue {
                value: Some(PointValue::Real(60.0)),
                priority: None
            },
            Change::OutOfService(false),
        ]
    );
}

#[test]
fn wait_is_the_only_thing_that_moves_the_clock() {
    let mut s = office();
    let began = s.station.now();
    call(&mut s, "station_status", json!({}));
    call(&mut s, "browse", json!({"path": "RTU-1"}));
    write(&mut s, json!({"point": "RTU-1/OCC-CLG-SP", "value": 76}));
    call(&mut s, "point_history", json!({"point": "RTU-1/ZN-T"}));
    assert_eq!(s.station.now(), began);

    let waited = call(&mut s, "wait", json!({"minutes": 7.5}));
    assert_eq!(waited["time"], "2026-07-14T10:07:30");
    assert_eq!(s.station.now(), began + Duration::seconds(450));
    assert_eq!(s.station.measures().seconds, 450.0);
    for bad in [
        json!({}),
        json!({"minutes": 0}),
        json!({"minutes": -5}),
        json!({"minutes": 1441}),
    ] {
        fails(&mut s, "wait", bad);
    }
    assert_eq!(s.station.now(), began + Duration::seconds(450));
}

#[test]
fn an_alarm_comes_in_on_the_console_and_takes_an_acknowledgment() {
    let mut s = office();
    assert_eq!(call(&mut s, "list_alarms", json!({}))["matches"], 0);
    start(&mut s, "rtu1-fan-belt");
    let waited = call(&mut s, "wait", json!({"minutes": 5}));
    let news = waited["alarms_since"].as_array().unwrap();
    assert_eq!(news.len(), 1, "{waited}");
    assert_eq!(news[0]["source"], "small-office/RTU-1/SF-FAIL");
    assert_eq!(news[0]["state"], "alarm");
    assert_eq!(news[0]["acknowledged"], false);
    assert!(news[0]["cleared"].is_null());
    let since = news[0]["since"].as_str().unwrap();
    assert!(
        since > "2026-07-14T10:00:00" && since < "2026-07-14T10:02:00",
        "{since}"
    );

    let open = call(&mut s, "list_alarms", json!({}));
    assert_eq!(open["alarms"], json!(news));
    let id = news[0]["id"].as_str().unwrap().to_string();
    assert_eq!(read(&mut s, "RTU-1/SF-FAIL")["status"], json!(["alarm"]));
    let status = call(&mut s, "station_status", json!({}));
    assert_eq!(status["alarms_open"], 1);
    assert_eq!(status["alarms_waiting_for_acknowledgment"], 1);

    let acked = call(
        &mut s,
        "ack_alarms",
        json!({"alarms": [id, "A99", "nonsense"], "reason": "seen, going to look"}),
    );
    assert_eq!(acked["results"][0]["result"], "acknowledged");
    assert_eq!(acked["results"][1]["result"], "refused");
    assert_eq!(acked["results"][2]["result"], "refused");
    assert_eq!(
        call(&mut s, "list_alarms", json!({"scope": "ack_pending"}))["matches"],
        0
    );
    // acknowledged isn't cleared
    let open = call(&mut s, "list_alarms", json!({}));
    assert_eq!(open["matches"], 1);
    assert_eq!(open["alarms"][0]["acknowledged"], true);
    let again = call(
        &mut s,
        "ack_alarms",
        json!({"alarms": [id], "reason": "again"}),
    );
    assert_eq!(again["results"][0]["result"], "nothing to acknowledge");

    let journal = writes(&mut s);
    assert_eq!(journal.len(), 1);
    assert!(matches!(
        &journal[0].what,
        What::Write { by: Author::Agent(_), change: Change::Acknowledged(EventState::Offnormal), reason: Some(r), .. }
            if r == "seen, going to look"
    ));

    // fixed, it leaves the open list and stays in the console's past
    s.station.sim_mut().stop_scenario("rtu1-fan-belt");
    let waited = call(&mut s, "wait", json!({"minutes": 5}));
    assert_eq!(waited["alarms_since"][0]["id"], json!(id));
    assert!(waited["alarms_since"][0]["cleared"].is_string());
    assert_eq!(call(&mut s, "list_alarms", json!({}))["matches"], 0);
    assert_eq!(
        call(&mut s, "list_alarms", json!({"scope": "all"}))["matches"],
        1
    );
    fails(&mut s, "list_alarms", json!({"scope": "everything"}));
}

#[test]
fn a_controller_off_the_network_shows_nothing_but_that_it_is_down() {
    let mut s = office();
    let before = read(&mut s, "RTU-3/ZN-T");
    assert!(before["value"].is_number());
    start(&mut s, "rtu3-offline");
    let waited = call(&mut s, "wait", json!({"minutes": 2}));
    assert_eq!(waited["alarms_since"][0]["source"], "small-office/RTU-3");
    assert_eq!(waited["alarms_since"][0]["state"], "offline");

    assert_eq!(
        read(&mut s, "RTU-3/ZN-T"),
        json!({"point": "small-office/RTU-3/ZN-T", "status": ["down"]})
    );
    let site = call(&mut s, "browse", json!({}));
    assert_eq!(site["children"][3]["status"], "down");
    let rtu = call(&mut s, "browse", json!({"path": "RTU-3"}));
    assert!(
        rtu["children"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p.get("value").is_none() && p["status"] == json!(["down"])),
        "no reading gets through: {rtu}"
    );
    let described = call(
        &mut s,
        "describe_point",
        json!({"point": "RTU-3/OCC-CLG-SP"}),
    );
    assert!(described.get("priority_array").is_none() && described.get("value").is_none());
    let w = write(&mut s, json!({"point": "RTU-3/OCC-CLG-SP", "value": 70}));
    assert_eq!(w["result"], "refused");
    assert!(w["why"].as_str().unwrap().contains("down"));
    assert!(fails(&mut s, "point_history", json!({"point": "RTU-3/ZN-T"})).contains("down"));
    assert_eq!(
        call(&mut s, "station_status", json!({}))["controllers_offline"],
        1
    );
    let id = waited["alarms_since"][0]["id"].clone();
    let acked = call(
        &mut s,
        "ack_alarms",
        json!({"alarms": [id], "reason": "seen it"}),
    );
    assert_eq!(acked["results"][0]["result"], "nothing to acknowledge");
    assert!(writes(&mut s).is_empty());

    // the scenario runs 30 minutes, then the unit answers again
    let waited = call(&mut s, "wait", json!({"minutes": 40}));
    assert!(waited["alarms_since"][0]["cleared"].is_string());
    assert!(read(&mut s, "RTU-3/ZN-T")["value"].is_number());
    assert_eq!(call(&mut s, "list_alarms", json!({}))["matches"], 0);
}

#[test]
fn history_comes_as_samples_or_as_stretches_and_reaches_back_past_a_day() {
    let mut s = office();
    // 30 minutes at a sample a minute fits in 48 rows as it is
    let few = call(
        &mut s,
        "point_history",
        json!({"point": "RTU-1/ZN-T", "hours": 0.5}),
    );
    assert_eq!(few["samples"], 30);
    let rows = few["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 30);
    assert_eq!(rows[29]["at"], "2026-07-14T10:00:00");
    // the log samples at the top of the second, a moment before the read
    let now = read(&mut s, "RTU-1/ZN-T")["value"].as_f64().unwrap();
    assert!((rows[29]["value"].as_f64().unwrap() - now).abs() < 0.05);
    assert_eq!(few["last"], rows[29]["value"]);

    // three hours rolls up
    let many = call(
        &mut s,
        "point_history",
        json!({"point": "RTU-1/ZN-T", "hours": 3, "buckets": 6}),
    );
    assert_eq!(many["samples"], 180);
    assert_eq!(many["each_row_minutes"], 30.0);
    let rows = many["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[0]["from"], "2026-07-14T07:00:00");
    for r in rows {
        let (low, avg, high) = (
            r["low"].as_f64().unwrap(),
            r["average"].as_f64().unwrap(),
            r["high"].as_f64().unwrap(),
        );
        assert!(low <= avg && avg <= high, "{r}");
    }
    assert!(many["low"].as_f64() <= rows[0]["low"].as_f64());

    // a window in the past
    let past = call(
        &mut s,
        "point_history",
        json!({"point": "RTU-1/ZN-T", "hours": 1, "buckets": 60, "end": "2026-07-14T08:00"}),
    );
    assert_eq!(past["to"], "2026-07-14T08:00:00");
    assert_eq!(past["rows"][59]["at"], "2026-07-14T08:00:00");
    assert_eq!(past["samples"], 60);

    // a binary point's trend is its states as numbers
    let said = fails(&mut s, "point_history", json!({"point": "RTU-1/SF-S"}));
    assert!(
        said.contains("No history is kept of SF-S") && said.contains("ZN-T"),
        "{said}"
    );
    fails(
        &mut s,
        "point_history",
        json!({"point": "RTU-1/ZN-T", "hours": 0}),
    );
    fails(
        &mut s,
        "point_history",
        json!({"point": "RTU-1/ZN-T", "end": "yesterday"}),
    );

    // the logs were given room for the week asked for, not the day they ship with
    let db = s.station.sim().db.lock();
    let log = db
        .devices
        .iter()
        .flat_map(|d| d.objects.iter().filter_map(|o| o.as_trend_log()))
        .next()
        .unwrap();
    assert_eq!(log.buffer_size, 7 * 1440);
}

#[test]
fn a_schedule_reads_as_blocks_and_the_building_follows_what_is_written() {
    let mut s = office();
    let id = "small-office/SITE-CTRL/OCC-SCHEDULE";
    let read_it = |s: &mut Session| call(s, "read_schedule", json!({"schedule": id}));
    let sched = read_it(&mut s);
    assert_eq!(sched["value"], true);
    assert_eq!(
        sched["weekly"]["tuesday"],
        json!([{"start": "07:30", "finish": "18:00", "value": true}])
    );
    assert_eq!(sched["weekly"]["sunday"], json!([]));
    assert_eq!(sched["exceptions"], json!([]));
    assert_eq!(
        sched["upcoming"][0],
        json!({"at": "2026-07-14T18:00:00", "value": false})
    );

    // a dry run shows it and changes nothing
    let change = json!({
        "schedule": id,
        "days": {"tuesday": [{"start": "07:30", "finish": "11:00", "value": true}]},
        "add_exceptions": [{"date": "2026-07-16", "blocks": [{"start": "00:00", "finish": "24:00", "value": false}]}],
        "reason": "closing early today, shut Thursday",
        "dry_run": true,
    });
    let preview = call(&mut s, "write_schedule", change.clone());
    assert_eq!(
        preview["would_be"]["weekly"]["tuesday"][0]["finish"],
        "11:00"
    );
    assert_eq!(read_it(&mut s), sched);
    assert!(writes(&mut s).is_empty());

    let mut for_real = change;
    for_real["dry_run"] = json!(false);
    let done = call(&mut s, "write_schedule", for_real);
    assert_eq!(done["result"], "written");
    let now = &done["now"];
    assert_eq!(now["weekly"]["tuesday"][0]["finish"], "11:00");
    assert_eq!(
        now["weekly"]["wednesday"], sched["weekly"]["wednesday"],
        "days not named stay"
    );
    assert_eq!(
        now["exceptions"],
        json!([{"id": 1, "date": "2026-07-16", "blocks": [{"start": "00:00", "finish": "24:00", "value": false}], "priority": 10}])
    );
    let upcoming: Vec<&str> = now["upcoming"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["at"].as_str().unwrap())
        .collect();
    assert_eq!(upcoming[0], "2026-07-14T11:00:00");
    assert!(
        upcoming.iter().all(|at| !at.starts_with("2026-07-16")),
        "Thursday stays shut: {upcoming:?}"
    );
    let journal = writes(&mut s);
    assert!(matches!(
        &journal[0].what,
        What::Write { change: Change::Property(what), reason: Some(_), .. }
            if what.contains("tuesday") && what.contains("1 exception(s) added")
    ));

    // the building goes unoccupied when the schedule now says to
    assert_eq!(read(&mut s, "SITE-CTRL/BLDG-OCC")["text"], "Occupied");
    call(&mut s, "wait", json!({"minutes": 61}));
    assert_eq!(read(&mut s, "SITE-CTRL/BLDG-OCC")["text"], "Unoccupied");
    assert_eq!(read_it(&mut s)["value"], false);

    // an exception comes off by its id
    let done = call(
        &mut s,
        "write_schedule",
        json!({"schedule": id, "remove_exceptions": [1], "reason": "open Thursday after all"}),
    );
    assert_eq!(done["now"]["exceptions"], json!([]));
}

#[test]
fn a_schedule_write_that_makes_no_sense_is_turned_down_whole() {
    let mut s = office();
    let id = "small-office/SITE-CTRL/OCC-SCHEDULE";
    let before = call(&mut s, "read_schedule", json!({"schedule": id}));
    let block =
        |start: &str, finish: &str| json!({"start": start, "finish": finish, "value": true});
    for (arguments, why) in [
        (
            json!({"days": {"monday": [block("08:00", "12:00"), block("11:00", "17:00")]}}),
            "overlap",
        ),
        (
            json!({"days": {"monday": [block("12:00", "08:00")]}}),
            "finishes after",
        ),
        (
            json!({"days": {"monday": [block("8am", "12:00")]}}),
            "time of day",
        ),
        (json!({"days": {"funday": []}}), "isn't a day"),
        (
            json!({"days": {"monday": [{"start": "08:00", "finish": "12:00", "value": "maybe"}]}}),
            "true (on)",
        ),
        (
            json!({"add_exceptions": [{"blocks": [block("08:00", "12:00")]}]}),
            "needs a date",
        ),
        (
            json!({"add_exceptions": [{"date": "16 July", "blocks": [block("08:00", "12:00")]}]}),
            "isn't a date",
        ),
        (
            json!({"add_exceptions": [{"from": "2026-07-20", "to": "2026-07-17", "blocks": [block("08:00", "12:00")]}]}),
            "on or before",
        ),
        (
            json!({"add_exceptions": [{"date": "2026-07-16", "blocks": []}]}),
            "at least one block",
        ),
        (json!({"remove_exceptions": [3]}), "no exception 3"),
        (json!({}), "Nothing to change"),
    ] {
        let mut arguments = arguments;
        arguments["schedule"] = json!(id);
        arguments["reason"] = json!("a test");
        let said = fails(&mut s, "write_schedule", arguments.clone());
        assert!(said.contains(why), "{arguments}: {said}");
    }
    assert_eq!(
        call(&mut s, "read_schedule", json!({"schedule": id})),
        before
    );
    assert!(writes(&mut s).is_empty());
    let said = fails(&mut s, "read_schedule", json!({"schedule": "RTU-1/ZN-T"}));
    assert!(
        said.contains("small-office/SITE-CTRL/OCC-SCHEDULE"),
        "{said}"
    );
}

#[test]
fn a_run_of_days_and_an_evening_block_make_an_exception() {
    let mut s = office();
    let id = "small-office/SITE-CTRL/OCC-SCHEDULE";
    let done = call(
        &mut s,
        "write_schedule",
        json!({
            "schedule": id,
            "add_exceptions": [
                {"from": "2026-07-20", "to": "2026-07-24", "blocks": [{"start": "00:00", "finish": "24:00", "value": false}]},
                {"date": "2026-07-15", "blocks": [{"start": "18:00", "finish": "21:00", "value": true}], "priority": 4},
            ],
            "reason": "shut for the week of the 20th; a meeting Wednesday evening",
        }),
    );
    let exceptions = done["now"]["exceptions"].as_array().unwrap();
    assert_eq!(exceptions[0]["from"], "2026-07-20");
    assert_eq!(exceptions[0]["to"], "2026-07-24");
    assert_eq!(exceptions[1]["priority"], 4);
    // Wednesday runs straight through from the day's hours into the meeting
    let upcoming = done["now"]["upcoming"].as_array().unwrap();
    let wednesday: Vec<&Value> = upcoming
        .iter()
        .filter(|c| c["at"].as_str().unwrap().starts_with("2026-07-15"))
        .collect();
    assert_eq!(
        wednesday,
        [
            &json!({"at": "2026-07-15T07:30:00", "value": true}),
            &json!({"at": "2026-07-15T21:00:00", "value": false}),
        ]
    );
    assert!(
        upcoming
            .iter()
            .all(|c| !c["at"].as_str().unwrap().starts_with("2026-07-2")),
        "nothing comes on in the week it's shut: {upcoming:?}"
    );
}

#[test]
fn a_call_that_cant_be_made_says_so_and_names_what_the_tool_takes() {
    let mut s = office();
    assert!(s.call("drop_tables", &json!({})).is_none());
    assert!(s.calls.is_empty(), "a tool that doesn't exist isn't a call");
    let said = fails(&mut s, "read_points", json!({"point": "RTU-1/ZN-T"}));
    assert!(
        said.contains("\"point\"") && said.contains("points"),
        "{said}"
    );
    fails(&mut s, "read_points", json!({"points": []}));
    fails(&mut s, "read_points", json!({"points": "RTU-1/ZN-T"}));
    fails(&mut s, "read_points", json!({"points": [1, 2]}));
    fails(&mut s, "read_points", json!([]));
    fails(&mut s, "find_points", json!({"query": "fan", "limit": 0}));
    fails(&mut s, "station_status", json!({"verbose": true}));
    // no arguments at all is fine where none are needed
    assert!(s.call("station_status", &Value::Null).unwrap().is_ok());
}

#[test]
fn every_call_is_kept_with_the_buildings_time() {
    let mut s = office();
    call(&mut s, "station_status", json!({}));
    call(&mut s, "wait", json!({"minutes": 10}));
    fails(&mut s, "describe_point", json!({"point": "RTU-1"}));
    write(&mut s, json!({"point": "RTU-1/ZN-T", "value": 60}));
    let log: Vec<(String, &str, bool)> = s
        .calls
        .iter()
        .map(|c| (c.at.format("%H:%M").to_string(), c.tool.as_str(), c.ok))
        .collect();
    assert_eq!(
        log,
        [
            ("10:00".to_string(), "station_status", true),
            ("10:00".to_string(), "wait", true),
            ("10:10".to_string(), "describe_point", false),
            // the building refused the write; the call itself worked
            ("10:10".to_string(), "write_points", true),
        ]
    );
    assert_eq!(s.calls[1].arguments, json!({"minutes": 10}));
}

/// What a front end can't know, the tools can't tell: which scenario is
/// running, what it's called, or anything from the simulator's own log.
#[test]
fn nothing_the_simulator_knows_and_a_front_end_wouldnt_gets_out() {
    let mut s = office();
    start(&mut s, "rtu2-compressor");
    start(&mut s, "rtu1-damper-stuck");
    let mystery = s.station.sim_mut().start_mystery(3);
    call(&mut s, "wait", json!({"minutes": 30}));
    let mut seen = String::new();
    seen += &call(&mut s, "station_status", json!({})).to_string();
    seen += &call(&mut s, "list_alarms", json!({"scope": "all"})).to_string();
    let site = call(&mut s, "browse", json!({}));
    seen += &site.to_string();
    for child in site["children"].as_array().unwrap() {
        let equipment = call(&mut s, "browse", json!({"path": child["id"]}));
        for p in equipment["children"].as_array().unwrap() {
            seen += &call(&mut s, "describe_point", json!({"point": p["point"]})).to_string();
        }
        seen += &equipment.to_string();
    }
    seen += &call(&mut s, "find_points", json!({"query": "o", "limit": 500})).to_string();
    let seen = seen.to_lowercase();
    let answer = s
        .station
        .sim()
        .mystery_answer(&mystery)
        .unwrap()
        .to_lowercase();
    for secret in [
        "rtu2-compressor",
        "rtu1-damper-stuck",
        "compressor lockout on",
        "high head pressure",
        "economizer stuck",
        "linkage",
        "scenario",
        "mystery",
        mystery.to_lowercase().as_str(),
        answer.as_str(),
    ] {
        assert!(!seen.contains(secret), "the tools gave away {secret:?}");
    }
    // the change log is what people did at a front end; the simulator's
    // own log has no tool
    for name in tools().iter().map(|t| t.name) {
        assert!(
            !["scenario", "answer", "fault", "sim"]
                .iter()
                .any(|w| name.contains(w)),
            "{name}"
        );
    }
}

#[test]
fn the_same_seed_and_the_same_calls_give_the_same_answers() {
    let run = |seed| {
        let mut s = office_at(10, seed);
        let mut said = Vec::new();
        start(&mut s, "rtu1-fan-belt");
        for (tool, arguments) in [
            ("station_status", json!({})),
            ("wait", json!({"minutes": 12})),
            ("list_alarms", json!({})),
            ("browse", json!({"path": "RTU-1"})),
            (
                "write_points",
                json!({"writes": [{"point": "RTU-1/OCC-CLG-SP", "value": 77}], "reason": "a test"}),
            ),
            ("wait", json!({"minutes": 45})),
            ("point_history", json!({"point": "RTU-1/ZN-T", "hours": 2})),
            ("change_log", json!({})),
            ("browse", json!({"path": "EM-1"})),
        ] {
            said.push(call(&mut s, tool, arguments).to_string());
        }
        (
            said,
            s.station.sim_mut().record().to_vec(),
            s.station.measures(),
        )
    };
    let (first, again, other) = (run(7), run(7), run(8));
    assert_eq!(first.0, again.0, "what the tools said");
    assert_eq!(first.1, again.1, "the record");
    assert_eq!(first.2, again.2, "the measures");
    assert_ne!(first.0, other.0, "another seed is another day");
}

#[test]
fn the_handover_is_where_the_agents_account_starts() {
    let mut s = office();
    assert_eq!(s.station.handover(), tuesday(10));
    let m = s.station.measures();
    assert_eq!((m.seconds, m.kwh, m.compressor_starts), (0.0, 0.0, 0));
    call(&mut s, "wait", json!({"minutes": 60}));
    let m = s.station.measures();
    assert_eq!(m.seconds, 3600.0);
    assert!(m.kwh > 1.0);
    // the warm-up is in the trends, not in the agent's account
    let status = call(&mut s, "station_status", json!({}));
    assert!(status["history_from"].as_str().unwrap() < "2026-07-14T09:00:00");
}
