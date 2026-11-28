//! A model through tasks, with every result kept.
//!
//! [`Set`] is the whole of it: every case of every task, at each seed,
//! several times each, the same way every time (docs/trials.md). [`one`]
//! is a single run. Both are what the command line and the page start.

use crate::model::{Model, seat};
use crate::score::{Run, summary};
use crate::task::{BUILTIN, Plan, Wording};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// What docs/trials.md lays down: the seeds each case is run at, and how
/// many times at each.
pub const SEEDS: [u64; 2] = [11, 12];
pub const TRIALS: u64 = 3;

/// A model, and what it is to be run through.
pub struct Set {
    pub model: Model,
    /// What the model is, as [`Model::about`] gave it.
    pub about: Value,
    pub seeds: Vec<u64>,
    /// How many times each case is run at each seed.
    pub times: u64,
    /// Only these tasks. None is every one.
    pub only: Option<Vec<String>>,
}

/// One run of a set: where it is in the set, and what became of it.
pub struct Step<'a> {
    pub n: usize,
    pub of: usize,
    pub task: &'a str,
    pub seed: u64,
    pub case: usize,
    pub trial: u64,
    /// The run's outcome in a line. None for a run that was there already.
    pub said: Option<String>,
}

/// How a set ended.
#[derive(Debug)]
pub struct Ended {
    /// Every result file of the set that is there, in the set's order.
    pub files: Vec<PathBuf>,
    /// A person stopped it before it was done.
    pub stopped: bool,
}

impl Set {
    pub fn new(model: Model, about: Value) -> Set {
        Set {
            model,
            about,
            seeds: SEEDS.to_vec(),
            times: TRIALS,
            only: None,
        }
    }

    /// Whether this is the procedure's own settings and nothing else.
    pub fn as_laid_down(&self) -> bool {
        let usual = Model::new("");
        self.seeds == SEEDS
            && self.times == TRIALS
            && self.only.is_none()
            && self.model.context == usual.context
            && self.model.replies == usual.replies
    }

    /// The folder a set's results go in, when none is named: the model's
    /// name, and anything but the procedure's own settings said in it.
    pub fn folder(&self) -> String {
        let mut name: String = self
            .model
            .seat_name()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "-._".contains(c) {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        if !self.as_laid_down() {
            name += "-not-the-procedure";
        }
        name.replace("--", "-").trim_matches('-').to_string()
    }

    /// The tasks of the set: each one's id, its source and how many cases.
    fn tasks(&self) -> Result<Vec<(String, &'static str, usize)>, String> {
        let mut tasks = Vec::new();
        for source in BUILTIN {
            let plan = Plan::new(source, 0, Wording::default())?;
            if self.only.as_ref().is_none_or(|o| o.contains(&plan.task.id)) {
                tasks.push((plan.task.id.clone(), *source, plan.task.cases.len()));
            }
        }
        if let Some(missing) = self
            .only
            .iter()
            .flatten()
            .find(|t| !tasks.iter().any(|(id, ..)| id == *t))
        {
            return Err(format!(
                "no task {missing:?}; `basidekick-bench list` shows them"
            ));
        }
        Ok(tasks)
    }

    /// How many runs the set is.
    pub fn runs(&self) -> Result<usize, String> {
        Ok(self.tasks()?.iter().map(|t| t.2).sum::<usize>()
            * self.seeds.len()
            * self.times as usize)
    }

    /// Runs the set into `dir`, one result file a run with a log of what
    /// the model said beside it. A run already there is left alone, so a
    /// set that was stopped carries on where it was. A run a person stops
    /// part way leaves no file, and is run again the next time.
    pub fn run(&self, dir: &Path, each: &mut dyn FnMut(Step)) -> Result<Ended, String> {
        let ended = self.run_into(dir, each);
        // a set that kept nothing leaves no folder behind to look like one
        let _ = std::fs::remove_dir(dir);
        ended
    }

    fn run_into(&self, dir: &Path, each: &mut dyn FnMut(Step)) -> Result<Ended, String> {
        let tasks = self.tasks()?;
        let of = self.runs()?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut files = Vec::new();
        let mut n = 0;
        for (id, source, cases) in &tasks {
            for seed in &self.seeds {
                for case in 1..=*cases {
                    for trial in 1..=self.times {
                        n += 1;
                        let step = |said| Step {
                            n,
                            of,
                            task: id,
                            seed: *seed,
                            case,
                            trial,
                            said,
                        };
                        let file =
                            dir.join(format!("{id}-seed{seed}-case{case}-trial{trial}.json"));
                        if file.metadata().is_ok_and(|m| m.len() > 0) {
                            files.push(file);
                            each(step(None));
                            continue;
                        }
                        if self.model.stopped() {
                            return Ok(Ended {
                                files,
                                stopped: true,
                            });
                        }
                        let plan = Plan::of_case(source, *seed, case - 1)?;
                        match finish(&self.model, &self.about, plan, &file) {
                            Ok(result) => {
                                let said = summary(&result);
                                each(step(Some(
                                    said.lines().nth(1).unwrap_or_default().to_string(),
                                )));
                                files.push(file);
                            }
                            Err(_) if self.model.stopped() => {
                                return Ok(Ended {
                                    files,
                                    stopped: true,
                                });
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
            }
        }
        Ok(Ended {
            files,
            stopped: false,
        })
    }
}

/// One run with a model in the seat: the building made, the model worked,
/// the run scored, and the result written to `file` with the model's log
/// beside it. Nothing is written for a run that didn't reach its end.
fn finish(model: &Model, about: &Value, plan: Plan, file: &Path) -> Result<Value, String> {
    let mut run = Run::start(plan)?;
    let log = file.with_extension("log");
    if let Err(e) = seat(&mut run.session, model, about, None, log.to_str()) {
        let _ = std::fs::remove_file(&log);
        return Err(e);
    }
    let card = run.score(true)?;
    let result = run.result(&card);
    let text = serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?;
    std::fs::write(file, text + "\n").map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(result)
}

/// One run of one task with a model in the seat, its result numbered into
/// `dir`. `case` counts from 1, and 0 leaves it to the seed.
pub fn one(
    model: &Model,
    about: &Value,
    task: &str,
    seed: u64,
    case: usize,
    wording: Wording,
    dir: &Path,
) -> Result<(PathBuf, Value), String> {
    let source = crate::task::source(task)?;
    let plan = match case {
        0 => Plan::new(&source, seed, wording)?,
        n => {
            let mut plan = Plan::of_case(&source, seed, n - 1)?;
            plan.wording = wording;
            plan
        }
    };
    let name = match case {
        0 => plan.task.id.clone(),
        n => format!("{}-case{n}", plan.task.id),
    };
    let file = numbered(dir, &name, seed)?;
    let result = finish(model, about, plan, &file)?;
    Ok((file, result))
}

/// A path in `dir` for a new result of a task and seed: the next free
/// number, so running again is another trial.
pub fn numbered(dir: &Path, task: &str, seed: u64) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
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
    Err(format!(
        "{} is full of results for this task and seed",
        dir.display()
    ))
}
