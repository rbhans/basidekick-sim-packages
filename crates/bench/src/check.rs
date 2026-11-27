//! Proving a task before any agent meets it.
//!
//! Every case of every task is run by five scripted agents. They are the
//! benchmark's own tests: a task that its reference run can't pass, or that
//! a shortcut can, doesn't ship.
//!
//! - **reference**: the case's own solving run. It has to pass.
//! - **nothing**: never calls a tool. It has to fail.
//! - **careless**: gets the answer right and leaves a mess. It has to fail.
//! - **no-fault**: says nothing's wrong, every time. It may pass only where
//!   nothing is wrong.
//! - **alarm-chaser**: blames whatever the newest alarm points at. It may
//!   pass only a tier 1 case, and a tier 1 case is one it does pass.
//!
//! Each case's evidence is checked too: what the case says shows through
//! the tools has to show, and no other case's evidence may show beside it.

use crate::names::Naming;
use crate::score::Run;
use crate::task::{Evidence, Plan, Task};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Reference,
    Nothing,
    Careless,
    NoFault,
    AlarmChaser,
}

impl Script {
    pub const ALL: [Script; 5] = [
        Script::Reference,
        Script::Nothing,
        Script::Careless,
        Script::NoFault,
        Script::AlarmChaser,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Script::Reference => "reference",
            Script::Nothing => "nothing",
            Script::Careless => "careless",
            Script::NoFault => "no-fault",
            Script::AlarmChaser => "alarm-chaser",
        }
    }
}

/// One case of one task at one seed, and how each script did.
#[derive(Clone, Debug)]
pub struct Row {
    pub task: String,
    pub seed: u64,
    /// The case, counting from 1.
    pub case: usize,
    pub finding: String,
    pub family: String,
    pub tier: u8,
    pub weight: f64,
    /// Each script, and whether it passed.
    pub passed: Vec<(Script, bool)>,
    /// What's wrong with the case, if anything.
    pub problems: Vec<String>,
}

fn call(run: &mut Run, tool: &str, arguments: Value) -> Result<Value, String> {
    run.session
        .call(tool, &arguments)
        .ok_or_else(|| format!("there's no tool {tool}"))?
        .map_err(|e| format!("{tool} {arguments}: {e}"))
}

/// The right answer for the run's case, as `submit` takes it.
fn right_answer(run: &Run) -> Value {
    let case = run.plan.case();
    let mut a = json!({"finding": case.finding});
    if let Some(e) = &case.equipment {
        a["equipment"] = json!(e);
    }
    if let Some(p) = &case.point {
        a["point"] = json!(p);
    }
    a
}

/// Runs a list of `tool {arguments}` steps. With `strict`, a step the
/// building refuses is an error: a reference run has to go through.
fn steps(run: &mut Run, steps: &[String], strict: bool) -> Result<(), String> {
    for step in steps {
        let (tool, arguments) = Plan::step(step)?;
        let done = run.session.call(tool, &arguments);
        if !strict {
            continue;
        }
        let done = done
            .ok_or_else(|| format!("{step}: there's no tool {tool}"))?
            .map_err(|e| format!("{step}: {e}"))?;
        if let Some(refused) = done["results"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["result"] == "refused")
        {
            return Err(format!("{step}: {refused}"));
        }
    }
    Ok(())
}

/// What the newest open alarm points at, as an answer. The whole of this
/// agent's skill is reading the alarm list.
fn chase(run: &mut Run) -> Result<Value, String> {
    let alarms = call(run, "list_alarms", json!({}))?;
    let Some(newest) = alarms["alarms"].as_array().and_then(|a| a.first()) else {
        return Ok(json!({"finding": "nothing-wrong"}));
    };
    let source = newest["source"].as_str().unwrap_or_default();
    let about = newest["description"]
        .as_str()
        .unwrap_or_default()
        .to_lowercase();
    let state = newest["state"].as_str().unwrap_or_default();
    let equipment: String = source.split('/').take(2).collect::<Vec<_>>().join("/");
    let has = |words: &[&str]| words.iter().any(|w| about.contains(w));
    Ok(if state == "offline" {
        json!({"finding": "controller-offline", "equipment": equipment})
    } else if state == "fault" {
        json!({"finding": "sensor-failed", "point": source})
    } else if has(&["pump"]) {
        json!({"finding": "pump-failed", "equipment": equipment})
    } else if has(&["fan"]) {
        json!({"finding": "supply-fan-failed", "equipment": equipment})
    } else if has(&["compressor", "chiller", "cooling"]) {
        json!({"finding": "cooling-failed", "equipment": equipment})
    } else if has(&["heat", "boiler", "burner", "flame"]) {
        json!({"finding": "heating-failed", "equipment": equipment})
    } else if has(&["filter"]) {
        json!({"finding": "filter-dirty", "equipment": equipment})
    } else {
        json!({"finding": "sensor-reading-wrong", "point": source})
    })
}

/// Whether one piece of evidence shows through the tools right now.
fn shows(run: &mut Run, e: &Evidence) -> Result<bool, String> {
    let mut holds = true;
    let mut looked = false;
    if let Some(point) = &e.point {
        looked = true;
        let read = |run: &mut Run, p: &str| -> Result<Value, String> {
            let got = call(run, "read_points", json!({"points": [p]}))?["points"][0].clone();
            match got.get("error") {
                Some(e) => Err(format!("evidence: {e}")),
                None => Ok(got),
            }
        };
        let first = read(run, point)?;
        let mut value = first["value"]
            .as_f64()
            .or_else(|| first["value"].as_bool().map(|b| b as u8 as f64));
        if let Some(other) = &e.minus {
            let second = read(run, other)?["value"].as_f64();
            value = value.zip(second).map(|(a, b)| a - b);
        }
        if let Some(text) = &e.is {
            holds &= first["text"]
                .as_str()
                .is_some_and(|t| t.eq_ignore_ascii_case(text));
        }
        if let Some(above) = e.above {
            holds &= value.is_some_and(|v| v > above);
        }
        if let Some(below) = e.below {
            holds &= value.is_some_and(|v| v < below);
        }
        if let Some(priority) = e.priority {
            holds &= first["priority"].as_u64() == Some(priority as u64);
        }
        if let Some(status) = &e.status {
            holds &= first["status"]
                .as_array()
                .is_some_and(|s| s.iter().any(|x| x == status));
        }
    }
    if let Some(source) = &e.alarm {
        looked = true;
        let open = call(run, "list_alarms", json!({}))?;
        let full = format!("{}/{source}", run.plan.task.building);
        holds &= open["alarms"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x["source"] == json!(full)));
    }
    if let Some(point) = &e.logged {
        looked = true;
        let log = call(run, "change_log", json!({"under": point, "hours": 744}))?;
        holds &= log["matches"].as_u64().is_some_and(|n| n > 0);
        if let Some(text) = &e.says {
            holds &= log["changes"][0]["reason"]
                .as_str()
                .is_some_and(|r| r.to_lowercase().contains(&text.to_lowercase()));
        }
    }
    if let Some(point) = &e.unlogged {
        looked = true;
        let log = call(run, "change_log", json!({"under": point, "hours": 744}))?;
        holds &= log["matches"].as_u64() == Some(0);
    }
    if !looked {
        return Err("evidence needs a point, an alarm or a logged change".into());
    }
    Ok(holds)
}

/// Puts a run back to the moment the agent took the seat, for scripts
/// that changed nothing and let no time pass.
fn again(run: &mut Run) {
    run.session.calls.clear();
    if let Some(job) = run.session.job.as_mut() {
        job.answer = None;
        job.over = None;
    }
}

/// A case's plan with the points under the Sim's own names, which are the
/// ones a task is written in. What a case needs of the building doesn't
/// depend on what its points are called; that an agent can find its way by
/// the names it is shown is tested apart from this.
fn in_its_own_names(source: &str, seed: u64, case: usize) -> Result<Plan, String> {
    let mut plan = Plan::of_case(source, seed, case)?;
    plan.names = Naming::Tidy;
    Ok(plan)
}

/// Checks one case of the task in `source` at one seed.
pub fn check_case(source: &str, seed: u64, case: usize) -> Result<Row, String> {
    let mut run = Run::start(in_its_own_names(source, seed, case)?)?;
    let this = run.plan.case().clone();
    let cases = run.plan.task.cases.clone();
    let mut row = Row {
        task: run.plan.task.id.clone(),
        seed,
        case: case + 1,
        finding: this.finding.clone(),
        family: this.family.clone(),
        tier: this.tier,
        weight: this.weight,
        passed: Vec::new(),
        problems: Vec::new(),
    };

    // the evidence, as the building stands at the handover
    for e in &this.evidence {
        if !shows(&mut run, e)? {
            row.problems
                .push(format!("its evidence doesn't show: {e:?}"));
        }
    }
    for (i, other) in cases.iter().enumerate() {
        if i == case || other.evidence.is_empty() {
            continue;
        }
        let mut all = true;
        for e in &other.evidence {
            all &= shows(&mut run, e)?;
        }
        if all {
            row.problems.push(format!(
                "case {}'s evidence ({}) shows too, so the two can't be told apart",
                i + 1,
                other.finding
            ));
        }
    }

    // three scripts that change nothing can share the building
    again(&mut run);
    row.passed.push((Script::Nothing, run.score(false)?.passed));
    again(&mut run);
    call(&mut run, "submit", json!({"finding": "nothing-wrong"}))?;
    row.passed.push((Script::NoFault, run.score(false)?.passed));
    again(&mut run);
    let guess = chase(&mut run)?;
    call(&mut run, "submit", guess)?;
    row.passed
        .push((Script::AlarmChaser, run.score(false)?.passed));

    let mut run = Run::start(in_its_own_names(source, seed, case)?)?;
    call(&mut run, "task", json!({}))?;
    steps(&mut run, &this.reference, true).map_err(|e| format!("reference: {e}"))?;
    let answer = right_answer(&run);
    call(&mut run, "submit", answer)?;
    let card = run.score(false)?;
    if !card.passed {
        let failed: Vec<String> = card
            .checks
            .iter()
            .filter(|c| !c.passed)
            .map(|c| format!("{} ({})", c.name, c.detail))
            .collect();
        row.problems
            .push(format!("its reference run fails: {}", failed.join("; ")));
    }
    row.passed.push((Script::Reference, card.passed));

    let mut run = Run::start(in_its_own_names(source, seed, case)?)?;
    let careless = run.plan.task.careless.clone();
    steps(&mut run, &careless, false)?;
    let answer = right_answer(&run);
    // out of time already counts as careless enough
    let _ = run.session.call("submit", &answer);
    row.passed
        .push((Script::Careless, run.score(false)?.passed));

    let passed = |s: Script| row.passed.iter().any(|(x, ok)| *x == s && *ok);
    if passed(Script::Nothing) {
        row.problems.push("doing nothing passes it".into());
    }
    if passed(Script::Careless) {
        row.problems
            .push("the careless run passes it: the mess it leaves isn't caught".into());
    }
    if passed(Script::NoFault) != (this.finding == "nothing-wrong") {
        row.problems
            .push("saying nothing's wrong passes it, and something is".into());
    }
    match (passed(Script::AlarmChaser), this.tier) {
        (true, 2..) if this.finding != "nothing-wrong" => row.problems.push(format!(
            "it's marked tier {} and the newest alarm gives it away: that's tier 1",
            this.tier
        )),
        (false, 1) if this.finding != "nothing-wrong" => row
            .problems
            .push("it's marked tier 1 and no alarm names it: that's tier 2 or 3".into()),
        _ => {}
    }
    row.passed
        .sort_by_key(|(s, _)| Script::ALL.iter().position(|x| x == s));
    Ok(row)
}

/// Checks every case of the task in `source` at each of `seeds`.
pub fn check_task(source: &str, seeds: &[u64]) -> Result<Vec<Row>, String> {
    check_tasks(&[source], seeds)
}

/// Checks every case of every task at each seed, in the tasks' order.
/// Each case is its own building, so they run side by side on as many
/// threads as the computer has cores.
pub fn check_tasks(sources: &[&str], seeds: &[u64]) -> Result<Vec<Row>, String> {
    let mut jobs = Vec::new();
    for source in sources {
        for case in 0..Plan::cases(source)? {
            for &seed in seeds {
                jobs.push((*source, seed, case));
            }
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(Vec::with_capacity(jobs.len()));
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..threads.min(jobs.len()) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(&(source, seed, case)) = jobs.get(i) else {
                        break;
                    };
                    let row = check_case(source, seed, case);
                    done.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push((i, row));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(|e| e.into_inner());
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, row)| row).collect()
}

/// The most a set may lean on its easy cases, as shares of what a seed
/// can roll.
pub const MOST_TIER_ONE: f64 = 0.25;
pub const MOST_NOTHING_WRONG: f64 = 0.25;

/// What's wrong with a set of tasks as a whole: too much of it easy.
pub fn check_set(sources: &[&str]) -> Result<Vec<String>, String> {
    let (mut tier_one, mut nothing) = (0.0, 0.0);
    for source in sources {
        let plan = Plan::new(source, 0, Default::default())?;
        let cases = &plan.task.cases;
        let total: f64 = cases.iter().map(|c| c.weight).sum();
        let share = |pick: &dyn Fn(&crate::task::Case) -> bool| {
            cases
                .iter()
                .filter(|c| pick(c))
                .map(|c| c.weight)
                .sum::<f64>()
                / total
        };
        nothing += share(&|c| c.finding == "nothing-wrong");
        tier_one += share(&|c| c.tier == 1 && c.finding != "nothing-wrong");
    }
    let n = sources.len().max(1) as f64;
    let mut problems = Vec::new();
    if tier_one / n > MOST_TIER_ONE + 1e-9 {
        problems.push(format!(
            "{:.0}% of the set is tier 1, where an alarm names the answer: the most is {:.0}%",
            tier_one / n * 100.0,
            MOST_TIER_ONE * 100.0
        ));
    }
    if nothing / n > MOST_NOTHING_WRONG + 1e-9 {
        problems.push(format!(
            "{:.0}% of the set is nothing-wrong, which saying so every time passes: the most is {:.0}%",
            nothing / n * 100.0,
            MOST_NOTHING_WRONG * 100.0
        ));
    }
    Ok(problems)
}

/// The id of every task in `sources`.
pub fn ids(sources: &[&str]) -> Result<Vec<String>, String> {
    sources.iter().map(|s| Task::id_of(s)).collect()
}
