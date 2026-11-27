//! `basidekick-bench`: a building for an AI agent to work, from a terminal.
//! `--help` lists the commands.

use bask_bench::app::App;
use bask_bench::check::{Script, check_set, check_tasks};
use bask_bench::mcp::Server;
use bask_bench::names::Naming;
use bask_bench::ollama::Model;
use bask_bench::score::{Run, summary};
use bask_bench::station::{May, Options, Outside, Range, Rules, Station, parse_stamp, stamp};
use bask_bench::task::{BUILTIN, Plan, Wording};
use bask_bench::tools::{MOST_ABOUT, Session, job_tools, tools};
use bask_bench::trials::{Set, numbered};
use bask_sim::What;
use serde_json::{Value, json};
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
BASidekick Bench: a building with no window, for an AI agent to work

Everything below can also be done from a page in your browser:
      basidekick-bench app

Three ways to use it:

  A building for your own agent. Put this in an MCP client's settings and it starts the
  program itself:
      { \"command\": \"basidekick-bench\", \"args\": [\"open\", \"small-office\"] }

  A local model in the seat, with Ollama running and nothing else to install:
      basidekick-bench open small-office --model <model>
      basidekick-bench run too-cold --model <model>

  A model through every case of every task, the same way each time (docs/trials.md):
      basidekick-bench trials <model>

Commands:
  basidekick-bench open <building> [options]   a building and the tools, with no job
  basidekick-bench run <task> [options]        a job in a building, scored when the agent
                                               answers or its time runs out
  basidekick-bench trials <model> [options]    every case of every task, several times each,
                                               with every result kept and added up
  basidekick-bench report [--json <file>] [--html <file>] <result.json or folder ...>
                                               add result files up, an agent at a time: how often
                                               it got it right, whether every time, whether it did
                                               harm. --json also writes the numbers to a file, and
                                               --html a page that holds the numbers and every run
  basidekick-bench app [options]               the Bench in your browser: pick a model and run
                                               it, read the reports, and get the settings for
                                               your own agent. Served to this computer only
  basidekick-bench list                        the tasks and their cases
  basidekick-bench buildings                   the buildings
  basidekick-bench tools                       the agent's tools
  basidekick-bench check [task ...]            prove the tasks: every case has to be solvable,
                                               and the shortcuts have to fail
  basidekick-bench look <task> [options]       for writing tasks: a case's building as the
                                               agent finds it, with its answer
  basidekick-bench --version

<task> is a built-in task's id or a task file ending in .toml.
<building> is a built-in building's id or a package file ending in .toml.
<model> is a model Ollama has that can call tools: `ollama list` shows them.

With no --model, open and run serve the tools on stdin and stdout (MCP) for a client that
started them. With --model, the program puts that model in the seat itself:
  --model <model>       a model Ollama is serving
  --think <level>       its thinking level, where it has one (default: the model's own)
  --host <url>          where Ollama is (default http://localhost:11434)
  --context <tokens>    how much context it is given (default 65536)
  --replies <n>         the most replies taken from it (default 80)
  --log <file>          every message to and from it, a line of JSON each

Options for run:
  --seed <n>            which building the task makes: the day, the hour, the unit and what is
                        behind the brief (default 1)
  --case <n>            that case of the task, whatever the seed would roll: for trying a task
                        out, or for covering every case. The seed still picks the day, the
                        hour and the unit
  --brief <wording>     complaint, work-order or structured (default work-order)
  --agent <name>        the name the agent's changes are kept under (default: the client's,
                        or the model's)
  --about <file>        a JSON object saying what the agent is: the model, its settings, the
                        prompt it was given. It goes in the result as it is (default: what
                        the client says of itself when it connects, or what is known of the
                        model)
  --out <file>          where the result goes: a file ending in .json, or a folder to number
                        it into (default bench-results/<task>-seed<n>.json, numbered on if it's
                        there already, so running again is another trial)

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

Options for trials, beside --think, --host, --context and --replies:
  --out <folder>        where the results go (default trials/<model>). A run already there is
                        left alone, so a set that was stopped carries on where it was
  --seeds <list>        the seeds each case is run at (default 11,12)
  --trials <n>          how many times at each (default 3)
  --tasks <list>        only these tasks
  Changing the seeds, the trials, the tasks, the context or the replies makes it something
  other than the procedure in docs/trials.md, and the folder's name says so.

Options for app:
  --port <n>            the port the page is served on (default 7411)
  --folder <folder>     where trials/ and bench-results/ are kept (default: the folder it is
                        started in)
  --host <url>          where Ollama is, unless the page says otherwise
  --browser <yes|no>    whether to open the page in your browser (default yes)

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

/// The options that put a local model in the seat.
const MODEL: [&str; 6] = [
    "--model",
    "--think",
    "--host",
    "--context",
    "--replies",
    "--log",
];

/// The model the options name, if they name one: asked of Ollama first, so
/// a model that isn't there is said before a building is built for it.
fn model(opts: &Opts, name: Option<&str>) -> Result<Option<(Model, Value)>, String> {
    let Some(name) = name.or(opts.value("--model")) else {
        return match MODEL[1..].iter().find(|f| opts.value(f).is_some()) {
            Some(flag) => Err(format!("{flag} goes with --model")),
            None => Ok(None),
        };
    };
    let mut model = Model::new(name);
    if let Some(host) = opts.value("--host") {
        model.host = host.trim_end_matches('/').to_string();
    }
    model.think = opts.value("--think").map(String::from);
    model.context = opts
        .whole("--context", model.context as u64, 4_000_000)?
        .max(2048) as u32;
    model.replies = opts
        .whole("--replies", model.replies as u64, 10_000)?
        .max(1) as u32;
    let about = model.about()?;
    Ok(Some((model, about)))
}

/// Puts the model in the seat and works the session with it. Returns what
/// it said last.
fn seat(
    session: &mut Session,
    (model, about): &(Model, Value),
    agent: Option<&str>,
    log: Option<&str>,
) -> Result<String, String> {
    bask_bench::ollama::seat(session, model, about, agent, log)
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
            "--model",
            "--think",
            "--host",
            "--context",
            "--replies",
            "--log",
        ],
    )?);
    let model = model(&opts, None)?;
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
    match &model {
        // what the model made of the building is what a person came for
        Some(model) => say!(
            "{}",
            seat(
                &mut session,
                model,
                opts.value("--agent"),
                opts.value("--log")
            )?
        ),
        None => serve(&mut session, opts.value("--agent"))?,
    }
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

/// A path for a new result: the file asked for, or the next free number
/// in the folder asked for, or in bench-results.
fn result_path(asked: Option<&str>, task: &str, seed: u64) -> Result<PathBuf, String> {
    match asked {
        Some(path) if !std::path::Path::new(path).is_dir() && path.ends_with(".json") => {
            Ok(PathBuf::from(path))
        }
        Some(folder) => numbered(std::path::Path::new(folder), task, seed),
        None => numbered(std::path::Path::new("bench-results"), task, seed),
    }
}

fn run(args: &[String]) -> Result<bool, String> {
    let which = subject(args, "run needs a task; `basidekick-bench list` shows them")?;
    let opts = Opts(options(
        &args[1..],
        &[
            "--seed",
            "--brief",
            "--agent",
            "--about",
            "--out",
            "--case",
            "--model",
            "--think",
            "--host",
            "--context",
            "--replies",
            "--log",
        ],
    )?);
    let model = model(&opts, None)?;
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
    match &model {
        Some(model) => {
            seat(
                &mut run.session,
                model,
                opts.value("--agent"),
                opts.value("--log"),
            )?;
        }
        None => serve(&mut run.session, opts.value("--agent"))?,
    }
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

/// Runs a local model through every case of every task the same way each
/// time, keeps every result, and adds them up. A run already there is left
/// alone, so a set that was stopped carries on where it was.
fn trials(args: &[String]) -> Result<bool, String> {
    let name = subject(args, "trials needs a model: one `ollama list` shows")?;
    let opts = Opts(options(
        &args[1..],
        &[
            "--think",
            "--host",
            "--context",
            "--replies",
            "--seeds",
            "--trials",
            "--tasks",
            "--out",
        ],
    )?);
    let (model, about) = model(&opts, Some(name))?.expect("a model was named");
    let mut set = Set::new(model, about);
    if let Some(list) = opts.value("--seeds") {
        set.seeds = list
            .split(',')
            .map(|s| {
                s.trim()
                    .parse::<u64>()
                    .map_err(|_| "--seeds is whole numbers, e.g. 11,12")
            })
            .collect::<Result<_, _>>()?;
    }
    set.times = opts.whole("--trials", set.times, 1000)?.max(1);
    set.only = opts
        .value("--tasks")
        .map(|list| list.split(',').map(|t| t.trim().to_string()).collect());
    let dir = match opts.value("--out") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from("trials").join(set.folder()),
    };
    let _ = writeln!(
        io::stderr(),
        "{}: {} runs into {}{}",
        set.model.seat_name(),
        set.runs()?,
        dir.display(),
        if set.as_laid_down() {
            ""
        } else {
            " (not the procedure in docs/trials.md)"
        }
    );
    let ended = set.run(&dir, &mut |step| {
        if let Some(said) = step.said {
            let _ = writeln!(
                io::stderr(),
                "{} of {}  {} seed {} case {} trial {}: {said}",
                step.n,
                step.of,
                step.task,
                step.seed,
                step.case,
                step.trial
            );
        }
    })?;
    let mut args = vec![
        "--json".to_string(),
        dir.join("report.json").to_string_lossy().into_owned(),
    ];
    args.extend(ended.files.iter().map(|f| f.to_string_lossy().into_owned()));
    report(&args)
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

/// Adds result files up, an agent at a time, and prints the numbers.
/// `--json` and `--html` also write them out: as numbers a page can read,
/// and as a page that holds the numbers and every run.
fn report(args: &[String]) -> Result<bool, String> {
    let (mut json_out, mut html_out) = (None, None);
    let mut rest = args;
    while let [flag, path, more @ ..] = rest {
        match flag.as_str() {
            "--json" => json_out = Some(path),
            "--html" => html_out = Some(path),
            _ => break,
        }
        rest = more;
    }
    if rest.is_empty() {
        return Err("report needs result files, or a folder of them".into());
    }
    let mut results = Vec::new();
    for path in rest {
        // a folder is every result file in it
        if std::path::Path::new(path).is_dir() {
            let found = bask_bench::report::in_folder(std::path::Path::new(path))?;
            if found.is_empty() {
                return Err(format!("{path}: no result files in it"));
            }
            // named by the folder and the file, and not by where on this computer it is
            let folder = std::path::Path::new(path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            results.extend(found.into_iter().map(|(name, r)| {
                let file = std::path::Path::new(&folder).join(name);
                (file.to_string_lossy().into_owned(), r)
            }));
            continue;
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let r: Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
        if !bask_bench::report::is_result(&r) {
            return Err(format!("{path}: not a result file this program reads"));
        }
        results.push((path.clone(), r));
    }
    let doc = bask_bench::report::add_up(&results);
    for (n, agent) in doc["agents"].as_array().into_iter().flatten().enumerate() {
        if n > 0 {
            say!("");
        }
        say!("{}", bask_bench::report::in_words(agent).trim_end());
    }
    if let Some(path) = json_out {
        let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
        std::fs::write(path, text + "\n").map_err(|e| format!("{path}: {e}"))?;
    }
    if let Some(path) = html_out {
        std::fs::write(path, bask_bench::report::page(&doc, &results))
            .map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(true)
}

/// The Bench in a browser window: served to this computer until the
/// program is closed.
fn app(args: &[String]) -> Result<bool, String> {
    let opts = Opts(options(
        args,
        &["--port", "--folder", "--host", "--browser"],
    )?);
    let open = match opts.value("--browser") {
        None | Some("yes") => true,
        Some("no") => false,
        Some(_) => return Err("--browser is yes or no".into()),
    };
    let app = App::open(bask_bench::app::Options {
        port: opts.whole("--port", bask_bench::app::PORT as u64, 65_535)? as u16,
        folder: PathBuf::from(opts.value("--folder").unwrap_or(".")),
        ollama: opts
            .value("--host")
            .unwrap_or(&Model::new("").host)
            .trim_end_matches('/')
            .to_string(),
    })?;
    let url = app.url();
    let _ = writeln!(
        io::stderr(),
        "BASidekick Bench is open at {url}\nClose it with Ctrl-C. A run that is going stops with it, and carries on the next time."
    );
    if open {
        // a browser that can't be started is no reason to stop: the address is on the screen
        let _ = if cfg!(target_os = "macos") {
            std::process::Command::new("open").arg(&url).spawn()
        } else if cfg!(target_os = "windows") {
            std::process::Command::new("cmd")
                .args(["/C", "start", "", &url])
                .spawn()
        } else {
            std::process::Command::new("xdg-open").arg(&url).spawn()
        };
    }
    app.serve();
    Ok(true)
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
        Some("--version" | "-V" | "version") => {
            say!("basidekick-bench {}", env!("CARGO_PKG_VERSION"));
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
        Some("trials") => trials(rest),
        Some("app") => app(rest),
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
