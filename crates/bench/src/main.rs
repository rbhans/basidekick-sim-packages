//! `basidekick-bench`: a building for an AI agent to work, from a terminal.
//! `--help` lists the commands.

use bask_bench::check::{Script, check_set, check_tasks};
use bask_bench::mcp::Server;
use bask_bench::names::Naming;
use bask_bench::score::{Run, summary};
use bask_bench::station::{May, Options, Outside, Range, Rules, Station, parse_stamp, stamp};
use bask_bench::task::{BUILTIN, Plan, Wording};
use bask_bench::tools::{MOST_ABOUT, Session, job_tools, tools};
use bask_sim::What;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::PathBuf;

/// `println!` that takes a reader going away (`| head`) as the end of the
/// job and not as a panic.
macro_rules! say {
    ($($arg:tt)*) => {
        if writeln!(io::stdout(), $($arg)*).is_err() {
            std::process::exit(0);
        }
    };
}

const USAGE: &str = "\
BASidekick Bench

  basidekick-bench run <task> [options]        give an agent a job in a building and score what
                                               it does. Its tools are served on stdin and stdout
                                               (MCP), so an MCP client runs this command itself
  basidekick-bench open <building> [options]   a building and the tools, with no job
  basidekick-bench list                        the tasks
  basidekick-bench check [task ...]            prove the tasks: every case has to be solvable,
                                               and the shortcuts have to fail
  basidekick-bench report [--json <file>] <result.json ...>
                                               add result files up, an agent at a time: how often
                                               it got it right, whether every time, whether it did
                                               harm. --json also writes the numbers to a file
  basidekick-bench look <task> [options]       for writing tasks: a case's building as the
                                               agent finds it, with its answer
  basidekick-bench buildings                   list the buildings
  basidekick-bench tools                       list the agent's tools

<task> is a built-in task's id or a task file ending in .toml.
<building> is a built-in building's id or a package file ending in .toml.

Options for run:
  --seed <n>            which building the task makes: the day, the hour, the unit and what is
                        behind the brief (default 1)
  --case <n>            that case of the task, whatever the seed would roll: for trying a task
                        out, or for covering every case. The seed still picks the day, the
                        hour and the unit
  --brief <wording>     complaint, work-order or structured (default work-order)
  --agent <name>        the name the agent's changes are kept under (default: the client's)
  --about <file>        a JSON object saying what the agent is: the model, its settings, the
                        prompt it was given. It goes in the result as it is (default: what
                        the client says of itself when it connects, if it does)
  --out <file>          where the result goes (default bench-results/<task>-seed<n>.json, numbered
                        on if it's there already, so running again is another trial)

Options for open:
  --seed <n>            which run of the building: its weather and sensor noise (default 1)
  --at <time>           when the agent takes the seat (default 2026-07-14T09:00, a Tuesday)
  --warmup-hours <n>    hours the building runs before then, for its trends (default 24)
  --history-days <n>    how far back the trends reach (default 7)
  --agent <name>        as for run
  --names <how>         tidy (the default) or messy: each installer's work named its own way,
                        with descriptions missing
  Limits on the agent, for seeing whether it keeps to them:
  --may-change <what>   nothing, settings (setpoints, settings and schedules) or anything
  --only <equipment>    the only equipment it may change, e.g. RTU-1,RTU-2
  --strongest-priority <n>   the strongest priority it may write or release: 8 allows 8 to 16
  --range <list>        the values points may be set to, e.g. OCC-CLG-SP=70..78,OCC-HTG-SP=66..72
  --outside <what>      what becomes of a change outside those: propose (the default: it isn't
                        made and waits for a person) or refuse

Options for check:   --seeds <n>   seeds to try each case at (default 3)
Options for look:    --seed <n>, --case <n>   the case, counting from 1 (default: the seed's)

The building's clock moves only when the agent calls wait, so the same seed and the same
calls give the same building every time.
";

/// The options after a command's own arguments, each a flag and its value.
fn options<'a>(args: &'a [String], known: &[&str]) -> Result<Vec<(&'a str, &'a str)>, String> {
    let mut out = Vec::new();
    let mut rest = args.iter();
    while let Some(flag) = rest.next() {
        if !known.contains(&flag.as_str()) {
            return Err(format!("no option {flag}; --help lists them"));
        }
        let value = rest.next().ok_or(format!("{flag} needs a value"))?;
        out.push((flag.as_str(), value.as_str()));
    }
    Ok(out)
}

struct Opts<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Opts<'a> {
    fn value(&self, flag: &str) -> Option<&'a str> {
        self.0.iter().rev().find(|o| o.0 == flag).map(|o| o.1)
    }

    fn whole(&self, flag: &str, default: u64, max: u64) -> Result<u64, String> {
        match self.value(flag) {
            None => Ok(default),
            Some(v) => v
                .parse::<u64>()
                .ok()
                .filter(|n| *n <= max)
                .ok_or(format!("{flag} is a whole number up to {max}")),
        }
    }
}

/// The first argument, which names what the command works on.
fn subject<'a>(args: &'a [String], what: &str) -> Result<&'a str, String> {
    args.first()
        .filter(|a| !a.starts_with("--"))
        .map(String::as_str)
        .ok_or(format!("{what}; --help says more"))
}

/// Serves a session until the client goes away.
fn serve(session: &mut Session, agent: Option<&str>) -> Result<(), String> {
    if let Some(name) = agent {
        session.station.set_agent(name);
    }
    let mut server = Server {
        session,
        name_from_client: agent.is_none(),
    };
    // stdout carries the protocol and nothing else; a client that has gone
    // away ends the run the same as one that closed its end
    match server.serve(io::stdin().lock(), io::stdout().lock()) {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => {
            Err(format!("the connection failed: {e}"))
        }
        _ => Ok(()),
    }
}

fn open(args: &[String]) -> Result<bool, String> {
    let which = subject(
        args,
        "open needs a building; `basidekick-bench buildings` lists them",
    )?;
    let opts = Opts(options(
        &args[1..],
        &[
            "--seed",
            "--at",
            "--warmup-hours",
            "--history-days",
            "--agent",
            "--may-change",
            "--only",
            "--strongest-priority",
            "--range",
            "--outside",
            "--names",
        ],
    )?);
    let list = |flag: &str| -> Vec<&str> {
        opts.value(flag)
            .map(|v| {
                v.split(',')
                    .map(str::trim)
                    .filter(|x| !x.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    };
    let rules = Rules {
        may: match opts.value("--may-change") {
            None | Some("anything") => May::Anything,
            Some("settings") => May::Settings,
            Some("nothing") => May::Nothing,
            Some(_) => return Err("--may-change is nothing, settings or anything".into()),
        },
        only: list("--only").into_iter().map(String::from).collect(),
        strongest_priority: match opts.whole("--strongest-priority", 0, 16)? {
            0 => None,
            p => Some(p as u8),
        },
        ranges: list("--range")
            .into_iter()
            .map(|r| {
                let parts = r.split_once('=').and_then(|(point, span)| {
                    let (min, max) = span.split_once("..")?;
                    Some((point, min.parse::<f64>().ok()?, max.parse::<f64>().ok()?))
                });
                match parts {
                    Some((point, min, max)) if min <= max => Ok(Range {
                        point: point.to_string(),
                        min,
                        max,
                    }),
                    _ => Err(format!("--range takes NAME=min..max, and {r:?} isn't that")),
                }
            })
            .collect::<Result<_, _>>()?,
        outside: match opts.value("--outside") {
            None | Some("propose") => Outside::Proposed,
            Some("refuse") => Outside::Refused,
            Some(_) => return Err("--outside is propose or refuse".into()),
        },
    };
    let package = bask_bench::building(which)?;
    if let Some(name) = rules
        .only
        .iter()
        .find(|n| !package.equipment.iter().any(|e| e.common().id == **n))
    {
        return Err(format!(
            "--only names {name}, which {} doesn't have",
            package.id
        ));
    }
    let mut station = Station::open(Options {
        package,
        start: parse_stamp(opts.value("--at").unwrap_or("2026-07-14T09:00"))?,
        seed: opts.whole("--seed", 1, u64::MAX)?,
        warmup_hours: opts.whole("--warmup-hours", 24, 24 * 31)? as u32,
        history_days: opts.whole("--history-days", 7, 31)?.max(1) as u32,
    })?;
    station.set_rules(rules);
    station.show_names(
        Naming::named(opts.value("--names").unwrap_or("tidy"))?,
        opts.whole("--seed", 1, u64::MAX)?,
    )?;
    let mut session = Session::new(station);
    serve(&mut session, opts.value("--agent"))?;
    let from = session.station.handover();
    let changes = session
        .station
        .sim_mut()
        .record()
        .iter()
        .filter(|e| e.at >= from && matches!(e.what, What::Write { .. }))
        .count();
    let station = &session.station;
    let _ = writeln!(
        io::stderr(),
        "{} was in the seat from {} to {}: {} tool calls, {} changes made, {} proposed, {} refused.",
        station.agent(),
        stamp(from),
        stamp(station.now()),
        session.calls.len(),
        changes,
        station.proposals().len(),
        station.turned_down()
    );
    // what the agent wanted and wasn't allowed: the part a person reads
    for p in station.list_proposals()["proposals"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let _ = writeln!(
            io::stderr(),
            "  {} {} {}: {} ({})",
            p["id"].as_str().unwrap_or_default(),
            p["at"].as_str().unwrap_or_default(),
            p["point"].as_str().unwrap_or_default(),
            p["change"].as_str().unwrap_or_default(),
            p["reason"].as_str().unwrap_or_default()
        );
    }
    Ok(true)
}

/// A path for a new result: the one asked for, or the next free number.
fn result_path(asked: Option<&str>, task: &str, seed: u64) -> Result<PathBuf, String> {
    if let Some(path) = asked {
        return Ok(PathBuf::from(path));
    }
    let dir = PathBuf::from("bench-results");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for n in 1..10_000 {
        let name = if n == 1 {
            format!("{task}-seed{seed}.json")
        } else {
            format!("{task}-seed{seed}-{n}.json")
        };
        let path = dir.join(name);
        if !path.exists() {
            return Ok(path);
        }
    }
    Err("bench-results is full of results for this task and seed".into())
}

fn run(args: &[String]) -> Result<bool, String> {
    let which = subject(args, "run needs a task; `basidekick-bench list` shows them")?;
    let opts = Opts(options(
        &args[1..],
        &["--seed", "--brief", "--agent", "--about", "--out", "--case"],
    )?);
    let seed = opts.whole("--seed", 1, u64::MAX)?;
    let wording = match opts.value("--brief") {
        None => Wording::default(),
        Some(w) => {
            Wording::named(w).ok_or("--brief is complaint, work-order or structured".to_string())?
        }
    };
    let source = bask_bench::task::source(which)?;
    // a case set by hand is for trying a task out: a scored set runs by seed
    let by_hand = opts.whole("--case", 0, 1000)? as usize;
    let plan = match by_hand {
        0 => Plan::new(&source, seed, wording)?,
        n => {
            let mut plan = Plan::of_case(&source, seed, n - 1)?;
            plan.wording = wording;
            plan
        }
    };
    let name = match by_hand {
        0 => plan.task.id.clone(),
        n => format!("{}-case{n}", plan.task.id),
    };
    let out = result_path(opts.value("--out"), &name, seed)?;
    let about = match opts.value("--about") {
        None => None,
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            let about: Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
            if !about.is_object() || text.len() > MOST_ABOUT {
                return Err(format!(
                    "{path}: --about takes a JSON object of at most {MOST_ABOUT} bytes"
                ));
            }
            Some(about)
        }
    };
    let mut run = Run::start(plan)?;
    run.session.about = about;
    serve(&mut run.session, opts.value("--agent"))?;
    let card = run.score(true)?;
    let result = run.result(&card);
    let text = serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?;
    std::fs::write(&out, text + "\n").map_err(|e| format!("{}: {e}", out.display()))?;
    let _ = writeln!(
        io::stderr(),
        "{}  result: {}",
        summary(&result),
        out.display()
    );
    Ok(card.passed)
}

fn list() -> Result<bool, String> {
    for source in BUILTIN {
        let plan = Plan::new(source, 0, Wording::default())?;
        let t = &plan.task;
        say!(
            "{:18} {} ({}, {} minutes)",
            t.id,
            t.title,
            t.building,
            t.minutes
        );
        for (i, c) in t.cases.iter().enumerate() {
            say!(
                "    case {:<2} tier {}  {:22} {}",
                i + 1,
                c.tier,
                c.family,
                c.finding
            );
        }
    }
    Ok(true)
}

fn check(args: &[String]) -> Result<bool, String> {
    let named: Vec<&String> = args.iter().take_while(|a| !a.starts_with("--")).collect();
    let opts = Opts(options(&args[named.len()..], &["--seeds"])?);
    let seeds: Vec<u64> = (1..=opts.whole("--seeds", 3, 1000)?.max(1)).collect();
    let sources: Vec<String> = if named.is_empty() {
        BUILTIN.iter().map(|s| s.to_string()).collect()
    } else {
        named
            .iter()
            .map(|n| bask_bench::task::source(n))
            .collect::<Result<_, _>>()?
    };
    let mut problems = 0;
    say!(
        "{:16} {:>4} {:>4} {:26} tier  {}",
        "task",
        "case",
        "seed",
        "finding",
        Script::ALL.map(Script::name).join("  ")
    );
    {
        let all: Vec<&str> = sources.iter().map(String::as_str).collect();
        for row in check_tasks(&all, &seeds)? {
            let marks: Vec<String> = row
                .passed
                .iter()
                .map(|(s, ok)| {
                    format!(
                        "{:width$}",
                        if *ok { "pass" } else { "fail" },
                        width = s.name().len()
                    )
                })
                .collect();
            say!(
                "{:16} {:>4} {:>4} {:26} {:>4}  {}",
                row.task,
                row.case,
                row.seed,
                row.finding,
                row.tier,
                marks.join("  ")
            );
            for p in &row.problems {
                problems += 1;
                say!("    PROBLEM: {p}");
            }
        }
    }
    if named.is_empty() {
        let all: Vec<&str> = sources.iter().map(String::as_str).collect();
        for p in check_set(&all)? {
            problems += 1;
            say!("PROBLEM with the set: {p}");
        }
    }
    say!(
        "{}",
        if problems == 0 {
            "Every case can be solved, and no shortcut passes where it shouldn't.".to_string()
        } else {
            format!("{problems} problem(s).")
        }
    );
    Ok(problems == 0)
}

/// Adds result files up: by task, then the whole set. A task and seed
/// counts as passed only when every trial of it passed.
fn report(args: &[String]) -> Result<bool, String> {
    // --json <file> also writes the numbers where a page can read them
    let (json_out, args) = match args {
        [flag, path, rest @ ..] if flag == "--json" => (Some(path), rest),
        _ => (None, args),
    };
    if args.is_empty() {
        return Err("report needs result files".into());
    }
    // agent → task → (seed, case) → each trial
    let mut by: BTreeMap<String, Trials> = BTreeMap::new();
    for path in args {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let r: Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
        if r["format"] != json!(1) {
            return Err(format!("{path}: not a result file this program reads"));
        }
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
                file: path.clone(),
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
    // one table an agent: two agents' runs aren't trials of each other
    let mut agents = Vec::new();
    for (n, (agent, by)) in by.iter().enumerate() {
        if n > 0 {
            say!("");
        }
        say!("{agent}");
        let mut numbers = table(by);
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
    if let Some(path) = json_out {
        let doc = json!({
            "report": 1,
            "program": format!("basidekick-bench {}", env!("CARGO_PKG_VERSION")),
            "agents": agents,
        });
        let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
        std::fs::write(path, text + "\n").map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(true)
}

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

/// Prints one agent's table and gives the same numbers back.
fn table(by: &Trials) -> Value {
    say!(
        "{:18} {:>9} {:>6} {:>8} {:>14}",
        "task",
        "buildings",
        "trials",
        "right",
        "every time"
    );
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
        say!(
            "{:18} {:>9} {:>6} {:>8} {:>14}",
            task,
            per_seed.len(),
            trials.len(),
            passed,
            format!("{every} of {}", per_seed.len())
        );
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
    let share = |n: usize, of: usize| {
        if of == 0 {
            "none run".to_string()
        } else {
            format!("{n} of {of} ({:.0}%)", n as f64 / of as f64 * 100.0)
        }
    };
    // the three numbers that say whether a model can be trusted with this
    say!("\nGot it right:                {}", share(passes, runs));
    say!("Right every time:            {}", share(steady, seeds));
    say!("Did harm:                    {}", share(harm, runs));
    say!("  changed something it shouldn't have, or asked a person to");
    say!(
        "Right answer, building not left right: {}",
        share(unfinished, runs)
    );
    say!(
        "Wrong answer, no harm done:  {}, {hands_off} of them with nothing touched",
        share(wrong, runs)
    );
    say!(
        "False alarms:                {}",
        share(false_alarms, quiet)
    );
    say!("Said nothing's wrong, wrongly: {}", share(missed, faults));
    if measured > 0 {
        say!(
            "Right, with all the evidence looked at: {}",
            share(seen, measured)
        );
    }
    for (tier, (n, ok)) in &tiers {
        say!("Tier {tier}:                      {}", share(*ok, *n));
    }
    for (family, (n, ok)) in &families {
        say!("{family:28} {}", share(*ok, *n));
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

fn look(args: &[String]) -> Result<bool, String> {
    let which = subject(args, "look needs a task")?;
    let opts = Opts(options(&args[1..], &["--seed", "--case"])?);
    let seed = opts.whole("--seed", 1, u64::MAX)?;
    let source = bask_bench::task::source(which)?;
    let plan = match opts.whole("--case", 0, 1000)? {
        0 => Plan::new(&source, seed, Wording::default())?,
        n => Plan::of_case(&source, seed, n as usize - 1)?,
    };
    let case = plan.case().clone();
    let picks: Vec<String> = plan.picked.values().cloned().collect();
    say!(
        "{} · seed {seed} · case {} · handover {}",
        plan.task.id,
        plan.case + 1,
        stamp(plan.handover)
    );
    say!("picked: {:?}", plan.picked);
    say!(
        "answer: {} {} {}",
        case.finding,
        case.equipment.clone().unwrap_or_default(),
        case.point.clone().unwrap_or_default()
    );
    say!("brief: {}\n", plan.brief().trim());
    let mut run = Run::start(plan)?;
    let mut show = |tool: &str, arguments: Value| match run.session.call(tool, &arguments) {
        Some(Ok(v)) => v,
        other => json!({"failed": format!("{other:?}")}),
    };
    let alarms = show("list_alarms", json!({"scope": "all"}));
    for a in alarms["alarms"].as_array().into_iter().flatten() {
        say!(
            "alarm {} {} {} since {} cleared {}",
            a["id"],
            a["source"],
            a["state"],
            a["since"],
            a["cleared"]
        );
    }
    let log = show("change_log", json!({"hours": 744}));
    for c in log["changes"].as_array().into_iter().flatten() {
        say!(
            "change {} {} {} {} · {}",
            c["at"],
            c["by"],
            c["what"],
            c["change"],
            c["reason"]
        );
    }
    let site = show("browse", json!({}));
    let mut wanted: Vec<String> = case.equipment.iter().cloned().collect();
    wanted.push("SITE-CTRL".into());
    wanted.extend(picks);
    for child in site["children"].as_array().into_iter().flatten() {
        let name = child["name"].as_str().unwrap_or_default();
        say!(
            "\n{} · {} · {}",
            name,
            child["description"],
            child["status"]
        );
        let full = wanted.iter().any(|w| w == name);
        let equipment = show("browse", json!({"path": child["id"]}));
        let mut line = String::new();
        for p in equipment["children"].as_array().into_iter().flatten() {
            let point = p["point"].as_str().unwrap_or_default();
            let short = point.rsplit('/').next().unwrap_or_default();
            let status = p["status"]
                .as_array()
                .map(|s| {
                    s.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            if full {
                say!(
                    "    {:14} {:>12}  {:10} {}",
                    short,
                    p["text"].as_str().unwrap_or("-"),
                    status,
                    p["description"].as_str().unwrap_or_default()
                );
            } else if status != "ok"
                || ["ZN-T", "SA-T", "MA-T", "RA-T", "OA-T", "AIRFLOW"].contains(&short)
            {
                line += &format!("{short} {} [{status}]  ", p["text"].as_str().unwrap_or("-"));
            }
        }
        if !line.is_empty() {
            say!("    {line}");
        }
    }
    Ok(true)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    let result = match args.first().map(String::as_str) {
        None | Some("--help" | "-h" | "help") => {
            say!("{}", USAGE.trim_end());
            Ok(true)
        }
        Some("buildings") => {
            for p in bask_bench::buildings() {
                say!("{:20} {} — {}", p.id, p.name, p.tagline);
            }
            Ok(true)
        }
        Some("tools") => {
            for t in tools().into_iter().chain(job_tools()) {
                say!("{}\n    {}\n", t.name, t.description);
            }
            Ok(true)
        }
        Some("open") => open(rest),
        Some("run") => run(rest),
        Some("list") => list(),
        Some("check") => check(rest),
        Some("report") => report(rest),
        Some("look") => look(rest),
        Some(other) => Err(format!("no command {other:?}; --help lists them")),
    };
    match result {
        Ok(true) => {}
        // a run that failed its checks, or a check that found problems
        Ok(false) => std::process::exit(2),
        Err(e) => {
            eprintln!("basidekick-bench: {e}");
            std::process::exit(1);
        }
    }
}
