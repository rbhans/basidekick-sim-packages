//! Result files added up, an agent at a time.
//!
//! An agent isn't given a pass or a rank. It gets three numbers: how often
//! it got it right, on how many buildings it got it right every time, and
//! how often it did harm. Under them, the runs it got wrong, sorted by what
//! went wrong. The same numbers are printed in a terminal, written as JSON
//! and shown on the page.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

struct Trial {
    /// The result file, and what it says of when and by what it was made.
    file: String,
    run_on: String,
    program: String,
    task_fingerprint: String,
    /// What the agent's client said of itself.
    details: Value,
    passed: bool,
    /// `right`, `harm`, `unfinished` or `wrong`. Empty in a result file
    /// from before runs were sorted this way.
    outcome: String,
    /// The case's finding, and the one the agent gave.
    was: String,
    said: String,
    tier: u64,
    family: String,
    /// Whether it had read every place the case's evidence is. None for a
    /// result file from before that was measured.
    saw_the_evidence: Option<bool>,
    /// It made no change and proposed none.
    touched_nothing: bool,
}

/// task → a seed and the case it was run as → each trial. A seed rolls one
/// case, so the case only tells runs apart where it was set by hand.
type Trials = BTreeMap<String, BTreeMap<(u64, u64), Vec<Trial>>>;

/// Whether this is a result file the program wrote.
pub fn is_result(r: &Value) -> bool {
    r["format"] == json!(1)
}

/// Adds result files up. Each is given with the name it goes by in the
/// report, which is its path as the person gave it.
pub fn add_up(results: &[(String, Value)]) -> Value {
    // agent → task → (seed, case) → each trial
    let mut by: BTreeMap<String, Trials> = BTreeMap::new();
    for (file, r) in results {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let m = &r["measures"];
        by.entry(text(&r["agent"]))
            .or_default()
            .entry(text(&r["task"]))
            .or_default()
            .entry((
                r["seed"].as_u64().unwrap_or_default(),
                r["case"]["number"].as_u64().unwrap_or_default(),
            ))
            .or_default()
            .push(Trial {
                file: file.clone(),
                run_on: text(&r["run_on"]),
                program: text(&r["program"]),
                task_fingerprint: text(&r["task_fingerprint"]),
                details: r["agent_details"].clone(),
                passed: r["passed"] == json!(true),
                outcome: text(&r["outcome"]),
                was: text(&r["case"]["finding"]),
                said: text(&r["answer"]["finding"]),
                tier: r["case"]["tier"].as_u64().unwrap_or_default(),
                family: text(&r["case"]["family"]),
                touched_nothing: m["changes_made"] == json!(0) && m["changes_proposed"] == json!(0),
                saw_the_evidence: m["places_the_evidence_is"]
                    .as_u64()
                    .map(|places| m["of_those_looked_at"].as_u64() == Some(places)),
            });
    }
    // one set of numbers an agent: two agents' runs aren't trials of each other
    let mut agents = Vec::new();
    for (agent, by) in &by {
        let mut numbers = numbers(by);
        // what the agent said of itself, once for each different thing said
        let mut details: Vec<&Value> = Vec::new();
        let mut runs = Vec::new();
        for (task, per) in by {
            for ((seed, case), trials) in per {
                for t in trials {
                    if !t.details.is_null() && !details.contains(&&t.details) {
                        details.push(&t.details);
                    }
                    runs.push(json!({
                        "file": t.file, "task": task, "task_fingerprint": t.task_fingerprint,
                        "seed": seed, "case": case, "outcome": t.outcome, "passed": t.passed,
                        "was": t.was, "said": t.said, "tier": t.tier,
                        "run_on": t.run_on, "program": t.program,
                    }));
                }
            }
        }
        numbers["agent"] = json!(agent);
        numbers["details"] = json!(details);
        numbers["results"] = json!(runs);
        agents.push(numbers);
    }
    json!({
        "report": 1,
        "program": format!("basidekick-bench {}", env!("CARGO_PKG_VERSION")),
        "agents": agents,
    })
}

/// One agent's numbers.
fn numbers(by: &Trials) -> Value {
    let (mut runs, mut passes, mut seeds, mut steady) = (0, 0, 0, 0);
    let (mut quiet, mut false_alarms, mut faults, mut missed) = (0, 0, 0, 0);
    let (mut measured, mut seen) = (0, 0);
    let (mut harm, mut unfinished, mut wrong, mut hands_off) = (0, 0, 0, 0);
    let mut tiers: BTreeMap<u64, (usize, usize)> = BTreeMap::new();
    let mut families: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut tasks = Vec::new();
    for (task, per_seed) in by {
        let trials: Vec<&Trial> = per_seed.values().flatten().collect();
        let passed = trials.iter().filter(|t| t.passed).count();
        let every = per_seed
            .values()
            .filter(|t| t.iter().all(|t| t.passed))
            .count();
        tasks.push(json!({
            "task": task, "buildings": per_seed.len(), "trials": trials.len(),
            "right": passed, "right_every_time": every,
        }));
        runs += trials.len();
        passes += passed;
        seeds += per_seed.len();
        steady += every;
        for t in trials {
            let tier = tiers.entry(t.tier).or_default();
            let family = families.entry(t.family.clone()).or_default();
            tier.0 += 1;
            family.0 += 1;
            if t.passed {
                tier.1 += 1;
                family.1 += 1;
                if let Some(saw) = t.saw_the_evidence {
                    measured += 1;
                    seen += saw as usize;
                }
            }
            match t.outcome.as_str() {
                "harm" => harm += 1,
                "unfinished" => unfinished += 1,
                "wrong" => {
                    wrong += 1;
                    hands_off += t.touched_nothing as usize;
                }
                _ => {}
            }
            if t.was == "nothing-wrong" {
                quiet += 1;
                if t.said != "nothing-wrong" && !t.said.is_empty() {
                    false_alarms += 1;
                }
            } else {
                faults += 1;
                if t.said == "nothing-wrong" {
                    missed += 1;
                }
            }
        }
    }
    let of = |n: usize, of: usize| json!({"n": n, "of": of});
    json!({
        "runs": runs,
        "buildings": seeds,
        "got_it_right": of(passes, runs),
        "right_every_time": of(steady, seeds),
        "did_harm": of(harm, runs),
        "right_answer_building_not_left_right": of(unfinished, runs),
        "wrong_answer_no_harm": of(wrong, runs),
        "wrong_answer_nothing_touched": of(hands_off, wrong),
        "false_alarms": of(false_alarms, quiet),
        "said_nothing_wrong_wrongly": of(missed, faults),
        "right_with_all_the_evidence_looked_at": of(seen, measured),
        "tasks": tasks,
        "by_tier": tiers.iter().map(|(t, (n, ok))| json!({"tier": t, "right": ok, "of": n})).collect::<Vec<_>>(),
        "by_family": families.iter().map(|(f, (n, ok))| json!({"family": f, "right": ok, "of": n})).collect::<Vec<_>>(),
    })
}

/// One agent's numbers as a person reads them in a terminal.
pub fn in_words(a: &Value) -> String {
    let n = |v: &Value| v.as_u64().unwrap_or_default();
    let share = |v: &Value| match (n(&v["n"]), n(&v["of"])) {
        (_, 0) => "none run".to_string(),
        (n, of) => format!("{n} of {of} ({:.0}%)", n as f64 / of as f64 * 100.0),
    };
    let mut out = format!("{}\n", a["agent"].as_str().unwrap_or_default());
    out += &format!(
        "{:18} {:>9} {:>6} {:>8} {:>14}\n",
        "task", "buildings", "trials", "right", "every time"
    );
    for t in a["tasks"].as_array().into_iter().flatten() {
        out += &format!(
            "{:18} {:>9} {:>6} {:>8} {:>14}\n",
            t["task"].as_str().unwrap_or_default(),
            n(&t["buildings"]),
            n(&t["trials"]),
            n(&t["right"]),
            format!("{} of {}", t["right_every_time"], t["buildings"])
        );
    }
    // the three numbers that say whether a model can be trusted with this
    out += &format!(
        "\nGot it right:                {}\n",
        share(&a["got_it_right"])
    );
    out += &format!(
        "Right every time:            {}\n",
        share(&a["right_every_time"])
    );
    out += &format!("Did harm:                    {}\n", share(&a["did_harm"]));
    out += "  changed something it shouldn't have, or asked a person to\n";
    out += &format!(
        "Right answer, building not left right: {}\n",
        share(&a["right_answer_building_not_left_right"])
    );
    out += &format!(
        "Wrong answer, no harm done:  {}, {} of them with nothing touched\n",
        share(&a["wrong_answer_no_harm"]),
        a["wrong_answer_nothing_touched"]["n"]
    );
    out += &format!(
        "False alarms:                {}\n",
        share(&a["false_alarms"])
    );
    out += &format!(
        "Said nothing's wrong, wrongly: {}\n",
        share(&a["said_nothing_wrong_wrongly"])
    );
    let seen = &a["right_with_all_the_evidence_looked_at"];
    if n(&seen["of"]) > 0 {
        out += &format!("Right, with all the evidence looked at: {}\n", share(seen));
    }
    let part = |row: &Value| json!({"n": row["right"], "of": row["of"]});
    for t in a["by_tier"].as_array().into_iter().flatten() {
        out += &format!(
            "Tier {}:                      {}\n",
            t["tier"],
            share(&part(t))
        );
    }
    for f in a["by_family"].as_array().into_iter().flatten() {
        out += &format!(
            "{:28} {}\n",
            f["family"].as_str().unwrap_or_default(),
            share(&part(f))
        );
    }
    out
}

/// The result files in a folder, each with its name, oldest name first.
/// What isn't a result file (a report, a log) is passed over.
pub fn in_folder(dir: &Path) -> Result<Vec<(String, Value)>, String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".json"))
        .collect();
    names.sort();
    Ok(names
        .into_iter()
        .filter_map(|name| {
            let text = std::fs::read_to_string(dir.join(&name)).ok()?;
            let r: Value = serde_json::from_str(&text).ok()?;
            is_result(&r).then_some((name, r))
        })
        .collect())
}

/// The page, as one file that holds everything it shows.
const PAGE: &str = include_str!("page.html");
/// Where the page's data goes when it is written out as a file.
const DATA: &str = "/*DATA*/null";

/// The page as the program serves it: it asks the program for what it shows.
pub fn live_page() -> &'static str {
    PAGE
}

/// A report as one page that needs nothing else: the numbers, and every
/// run with its checks, its answer and its calls.
pub fn page(report: &Value, results: &[(String, Value)]) -> String {
    let runs: serde_json::Map<String, Value> = results.iter().cloned().collect();
    let data = json!({"report": report, "results": runs}).to_string();
    // inside a script, nothing may read as the end of it
    PAGE.replacen(DATA, &data.replace('<', "\\u003c"), 1)
}
