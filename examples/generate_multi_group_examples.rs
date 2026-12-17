//! Примеры с несколькими разными группами ресурсов (разного размера), на которых `improve` помогает.
//!
//! Запуск: `cargo run --release --example generate_multi_group_examples`
//!
//! Создаёт в `examples/instances/multi_group/` по два маленьких и два средних примера.
//! В каждой задаче 3–4 группы ресурсов с разным числом машин. Один из маленьких примеров
//! (`small_2_early_start.json`) содержит ограничение раннего старта: у второй партии
//! `start_time` больше нуля, и ограничение действительно влияет на результат — без него
//! лучшая длительность была бы меньше. Остальные задачи отбираются так же, как в
//! `find_improving_tasks`: по тому, насколько `improve` улучшает лучшую стратегию.

use std::fmt::Write as _;
use std::path::Path;

use rand::{RngExt, SeedableRng, rngs::StdRng};
use rcpsp::instance::{BatchSpec, Instance, OperationSpec};
use rcpsp::priority::SortStrategy;
use rcpsp::schedule::Schedule;
use rcpsp::schedulers::{ParallelScheduler, Scheduler, SerialScheduler};
use rcpsp::solver::DEFAULT_IMPROVE_ROUNDS;
use rcpsp::time::Time;

struct Spec {
    file: &'static str,
    operations: usize,
    groups: usize,
    max_group_size: usize,
    max_duration: Time,
    edge_probability: f64,
    /// Ограничение раннего старта: у второй партии `start_time` = это значение.
    late_batch_start: Option<Time>,
    candidates: usize,
    seed: u64,
}

const SPECS: [Spec; 4] = [
    Spec { file: "small_1.json", operations: 10, groups: 3, max_group_size: 3, max_duration: 9, edge_probability: 0.18, late_batch_start: None, candidates: 30_000, seed: 2001 },
    Spec { file: "small_2_early_start.json", operations: 10, groups: 3, max_group_size: 3, max_duration: 9, edge_probability: 0.30, late_batch_start: Some(8), candidates: 60_000, seed: 2002 },
    Spec { file: "medium_1.json", operations: 30, groups: 4, max_group_size: 3, max_duration: 9, edge_probability: 0.06, late_batch_start: None, candidates: 8_000, seed: 2003 },
    Spec { file: "medium_2.json", operations: 30, groups: 4, max_group_size: 3, max_duration: 9, edge_probability: 0.05, late_batch_start: None, candidates: 8_000, seed: 2004 },
];

fn random_instance(rng: &mut StdRng, spec: &Spec) -> Instance {
    // Размеры групп различаются: хотя бы две разные величины, ни одна группа не пустая.
    let resource_groups = loop {
        let sizes: Vec<usize> = (0..spec.groups).map(|_| rng.random_range(1..=spec.max_group_size)).collect();
        if sizes.iter().any(|&s| s != sizes[0]) {
            break sizes;
        }
    };
    let batch_count = if spec.late_batch_start.is_some() { 2 } else { 1 };
    // Операции делятся между партиями поровну; в каждой группе не меньше двух операций.
    let mut groups: Vec<usize> = (0..spec.operations).map(|i| i % spec.groups).collect();
    for i in (1..groups.len()).rev() {
        groups.swap(i, rng.random_range(0..=i));
    }
    let operations: Vec<OperationSpec> = (0..spec.operations)
        .map(|id| OperationSpec { name: None, duration: rng.random_range(1..=spec.max_duration), batch: id * batch_count / spec.operations, group: groups[id] })
        .collect();
    let mut precedences = Vec::new();
    for from in 0..spec.operations {
        for to in from + 1..spec.operations {
            // При двух партиях связи только внутри партии: партии независимы, кроме общих ресурсов.
            if operations[from].batch == operations[to].batch && rng.random::<f64>() < spec.edge_probability {
                precedences.push((from, to));
            }
        }
    }
    let mut batches = vec![BatchSpec { start_time: 0, due_time: Time::MAX / 2, priority: 0 }];
    if let Some(start) = spec.late_batch_start {
        batches.push(BatchSpec { start_time: start, due_time: Time::MAX / 2, priority: 1 });
    }
    Instance { resource_groups, batches, operations, precedences, random_seed: 0 }
}

struct Run {
    before: Time,
    after: Time,
    /// Окончание каждой партии после улучшения.
    batch_ends: Vec<Time>,
}

fn run_all(base: &Schedule, scheduler: &dyn Scheduler) -> Option<Vec<Run>> {
    SortStrategy::all()
        .iter()
        .map(|&strategy| {
            let mut schedule = base.clone();
            schedule.compute(scheduler, strategy).ok()?;
            let before = schedule.total_execute_time();
            schedule.improve(scheduler, DEFAULT_IMPROVE_ROUNDS).ok()?;
            let mut batch_ends = vec![0; schedule.batches.len()];
            for op in &schedule.operations {
                let end = op.scheduled_span?.end;
                batch_ends[op.assigned_batch_id] = batch_ends[op.assigned_batch_id].max(end);
            }
            Some(Run { before, after: schedule.total_execute_time(), batch_ends })
        })
        .collect()
}

fn best_gain(runs: &[Run]) -> f64 {
    let before = runs.iter().map(|r| r.before).min().unwrap();
    let after = runs.iter().map(|r| r.after).min().unwrap();
    f64::from(before - after) / f64::from(before)
}

fn mean_gain(runs: &[Run]) -> f64 {
    runs.iter().map(|r| f64::from(r.before - r.after) / f64::from(r.before)).sum::<f64>() / runs.len() as f64
}

struct Candidate {
    instance: Instance,
    serial: Vec<Run>,
    parallel: Vec<Run>,
}

impl Candidate {
    fn score(&self) -> f64 {
        best_gain(&self.serial).min(best_gain(&self.parallel)) + 0.1 * mean_gain(&self.serial).min(mean_gain(&self.parallel))
    }

    fn runs(&self) -> impl Iterator<Item = &Run> {
        self.serial.iter().chain(&self.parallel)
    }

    fn best_before(&self) -> Time {
        self.runs().map(|r| r.before).min().unwrap()
    }

    fn best_after(&self) -> Time {
        self.runs().map(|r| r.after).min().unwrap()
    }
}

fn evaluate(instance: Instance) -> Option<Candidate> {
    let base = instance.to_schedule().ok()?;
    let serial = run_all(&base, &SerialScheduler)?;
    let parallel = run_all(&base, &ParallelScheduler)?;
    Some(Candidate { instance, serial, parallel })
}

/// Та же задача без ограничения раннего старта.
fn without_early_start(instance: &Instance) -> Instance {
    let mut relaxed = instance.clone();
    for batch in &mut relaxed.batches {
        batch.start_time = 0;
    }
    relaxed
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/instances/multi_group");
    std::fs::create_dir_all(&dir).unwrap();
    let mut readme = String::from("# Примеры с несколькими группами ресурсов\n\nФайлы создаёт `cargo run --release --example generate_multi_group_examples`. В каждой задаче 3–4 группы ресурсов\nс разным числом машин; `improve` на них улучшает лучшую из стратегий. Срок каждой партии равен лучшему найденному\nокончанию этой партии (у задач с одной партией — лучшей длительности).\n\n| Файл | Операций | Группы ресурсов (машин в группе) | Партии (start_time, due_time) | Лучшая стратегия без улучшения → с улучшением |\n|---|---|---|---|---|\n");

    for spec in &SPECS {
        let mut rng = StdRng::seed_from_u64(spec.seed);
        let mut best: Option<Candidate> = None;
        for _ in 0..spec.candidates {
            let Some(candidate) = evaluate(random_instance(&mut rng, spec)) else { continue };
            if candidate.score() <= 0.0 || best.as_ref().is_some_and(|b| b.score() >= candidate.score()) {
                continue;
            }
            if spec.late_batch_start.is_some() {
                // Ограничение должно работать: без него лучший результат строго короче.
                let Some(relaxed) = evaluate(without_early_start(&candidate.instance)) else { continue };
                if relaxed.best_after() >= candidate.best_after() {
                    continue;
                }
            }
            best = Some(candidate);
        }
        let Some(mut candidate) = best else {
            println!("{}: подходящая задача не найдена", spec.file);
            continue;
        };

        let batch_count = candidate.instance.batches.len();
        for batch in 0..batch_count {
            candidate.instance.batches[batch].due_time = if batch_count == 1 { candidate.best_after() } else { candidate.runs().map(|r| r.batch_ends[batch]).min().unwrap() };
        }
        std::fs::write(dir.join(spec.file), serde_json::to_string_pretty(&candidate.instance).unwrap() + "\n").unwrap();

        let batches: Vec<String> = candidate.instance.batches.iter().map(|b| format!("({}, {})", b.start_time, b.due_time)).collect();
        println!("{}: группы {:?}, партии {}, лучшая без улучшения {} → с улучшением {}", spec.file, candidate.instance.resource_groups, batches.join(" "), candidate.best_before(), candidate.best_after());
        let _ = writeln!(readme, "| `{}` | {} | {:?} | {} | {} → {} |", spec.file, candidate.instance.operations.len(), candidate.instance.resource_groups, batches.join(" "), candidate.best_before(), candidate.best_after());
    }

    readme.push_str("\n`small_2_early_start.json` содержит ограничение раннего старта: операции второй партии не могут начаться раньше её `start_time`.\nБез этого ограничения лучшая длительность была бы меньше (это проверяется при поиске).\n\nЗапуск: `cargo run --release -- --instance examples/instances/multi_group/small_1.json --problem`.\n");
    std::fs::write(dir.join("README.md"), readme).unwrap();
}
